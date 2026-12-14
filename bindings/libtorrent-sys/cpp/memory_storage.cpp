// Memory-only disk I/O implementation for libtorrent
// Used when cache_size = 0 (no disk writes)

#include "memory_storage.hpp"

#include <boost/asio/post.hpp>
#include <libtorrent/aux_/torrent.hpp>
#include <libtorrent/error_code.hpp>
#include <libtorrent/session_stats.hpp>
#include <openssl/sha.h>

#include <cstring>
#include <algorithm>
#include <atomic>
#include <unordered_set>

#include "rust/cxx.h"
#include "libtorrent-sys/src/lib.rs.h"

namespace libtorrent_wrapper {

// Registry of every live memory_disk_io instance (one per memory-only
// session). The previous design kept a single global pointer overwritten by
// each new session: with two memory sessions alive, direct piece reads and
// labels silently targeted only the most recently created session (and
// dangled after it was destroyed). Instances self-register/unregister under
// g_dio_mutex; free functions hold that mutex for their whole operation so
// an instance cannot be destroyed mid-lookup.
static std::unordered_set<memory_disk_io*> g_memory_disk_ios;
static std::mutex g_dio_mutex;
// Monotonic source of per-session tokens. Starts at 1 so token 0 can
// mean "no memory session" (disk-backed sessions never mint one).
static std::atomic<uint64_t> g_next_session_token{1};

// Caller must hold g_dio_mutex (which also pins instances against
// destruction for the duration of the lookup/use).
static memory_disk_io* find_instance_for_token(uint64_t token) {
  if (token == 0) return nullptr;
  for (auto* instance : g_memory_disk_ios) {
    if (instance->session_token() == token) return instance;
  }
  return nullptr;
}

namespace {

std::string sha1_hex(lt::sha1_hash const& hash) {
  static constexpr char const* digits = "0123456789abcdef";
  std::string out;
  out.reserve(40);
  for (std::size_t i = 0; i < hash.size(); ++i) {
    auto const byte = static_cast<unsigned char>(hash[static_cast<int>(i)]);
    out.push_back(digits[byte >> 4]);
    out.push_back(digits[byte & 0xF]);
  }
  return out;
}

// File-bounded size of a v2 piece: bytes of the piece that belong to
// its file, excluding alignment padding (libtorrent's piece_size2
// semantics). Returns 0 for an out-of-range piece.
std::size_t v2_file_extent(memory_torrent_storage const& st, int32_t piece) {
  if (piece < 0 || st.num_pieces <= 0 || piece >= st.num_pieces) {
    return 0;
  }
  auto const size2 = st.files.piece_size2(lt::piece_index_t(piece));
  return size2 > 0 ? static_cast<std::size_t>(size2) : 0;
}

// Expected stored size of a complete piece: the full piece length for
// every piece except the last, whose size is the remaining total size.
// Returns 0 for an out-of-range piece or a storage without piece
// metadata, which callers treat as "no complete copy possible here".
std::size_t expected_piece_size(memory_torrent_storage const& st, int32_t piece) {
  if (piece < 0 || st.num_pieces <= 0 || piece >= st.num_pieces ||
      st.piece_length <= 0) {
    return 0;
  }
  auto const piece_length = static_cast<std::size_t>(st.piece_length);
  if (piece != st.num_pieces - 1) {
    return piece_length;
  }
  auto const total = st.files.total_size();
  if (total <= 0) {
    return piece_length;
  }
  auto const last_start =
      piece_length * static_cast<std::size_t>(st.num_pieces - 1);
  auto const total_size = static_cast<std::size_t>(total);
  if (total_size <= last_start) {
    return piece_length;
  }
  return total_size - last_start;
}

} // namespace

// ============================================================================
// Constructor / destructor
// ============================================================================

memory_disk_io::memory_disk_io(lt::io_context &ioc, lt::counters &cnt)
    : m_ioc(ioc), m_counters(cnt),
      m_token(g_next_session_token.fetch_add(1, std::memory_order_relaxed)) {
  std::lock_guard<std::mutex> lock(g_dio_mutex);
  g_memory_disk_ios.insert(this);
}

memory_disk_io::~memory_disk_io() {
  std::lock_guard<std::mutex> lock(g_dio_mutex);
  g_memory_disk_ios.erase(this);
}

// ============================================================================
// buffer_allocator_interface
// ============================================================================

void memory_disk_io::free_disk_buffer(char *buf) {
  // We use simple new/delete for buffers
  delete[] buf;
}

#if LIBTORRENT_VERSION_NUM >= 20100
void memory_disk_io::free_multiple_buffers(lt::span<char *> bufs) {
  for (char *buf : bufs)
    free_disk_buffer(buf);
}
#endif

char *memory_disk_io::allocate_buffer() {
  // Allocate a 16KB block (standard libtorrent block size)
  return new char[16 * 1024];
}

// ============================================================================
// Torrent lifecycle
// ============================================================================

lt::storage_holder
memory_disk_io::new_torrent(lt::storage_params const &p,
                            std::shared_ptr<void> const &torrent) {
  auto storage = std::make_shared<memory_torrent_storage>();
  storage->files = p.files;
  storage->piece_length = p.files.piece_length();
  storage->num_pieces = p.files.num_pieces();
  // Label exactly, at creation time, from the torrent this storage
  // belongs to. v1/hybrid torrents carry their SHA-1 in the params.
  // v2-only torrents have a zero SHA-1 there, but libtorrent passes the
  // internal torrent object (disk_interface contract: the shared_ptr
  // holds the internal torrent object, which knows its info-hashes,
  // including for magnets before metadata) — recover the same get_best()
  // label the wrapper/Rust use. No later guessing needed; the
  // unambiguous-only fallback below is just a safety net.
  storage->v2_only = p.v2 && !p.v1;
  if (p.v1) {
    storage->info_hash = sha1_hex(p.info_hash);
  } else if (torrent) {
    auto const t = std::static_pointer_cast<lt::aux::torrent>(torrent);
    auto const ih = t->info_hash();
    // Guard against stamping a zero hash (torrent object not yet
    // associated with any info-hash); leaving it unlabeled lets the
    // unambiguous fallback label it later.
    if (ih.has_v1() || ih.has_v2()) {
      storage->info_hash = sha1_hex(ih.get_best());
    }
  }

  std::lock_guard<std::mutex> lock(m_mutex);
  lt::storage_index_t const idx = m_next_storage_index++;
  m_torrents[idx] = storage;

  return lt::storage_holder(idx, *this);
}

void memory_disk_io::remove_torrent(lt::storage_index_t idx) {
  std::lock_guard<std::mutex> lock(m_mutex);
  m_torrents.erase(idx);
}

std::shared_ptr<memory_torrent_storage>
memory_disk_io::get_storage(lt::storage_index_t idx) {
  std::lock_guard<std::mutex> lock(m_mutex);
  auto it = m_torrents.find(idx);
  return it != m_torrents.end() ? it->second : nullptr;
}

std::vector<std::shared_ptr<memory_torrent_storage>>
memory_disk_io::get_all_storages() {
  std::lock_guard<std::mutex> lock(m_mutex);
  std::vector<std::shared_ptr<memory_torrent_storage>> result;
  result.reserve(m_torrents.size());
  for (auto& [idx, st] : m_torrents) {
    result.push_back(st);
  }
  return result;
}

void memory_disk_io::label_unlabeled_storage_if_unambiguous(
    std::string const& info_hash) {
  // Safety-net fallback only (creation-time labeling is exact): label
  // solely when exactly one unlabeled storage exists in this instance,
  // so the candidate is unambiguous. With zero or several unlabeled
  // storages, do nothing instead of guessing which torrent the caller's
  // hash belongs to. Callers must additionally gate on the torrent being
  // v2-only (v1/hybrid storages are labeled at creation), so a v1
  // torrent's label call can never claim another torrent's storage.
  std::lock_guard<std::mutex> lock(m_mutex);
  memory_torrent_storage* sole = nullptr;
  for (auto& [idx, st] : m_torrents) {
    (void)idx;
    if (st && st->info_hash.empty()) {
      if (sole != nullptr) return;
      sole = st.get();
    }
  }
  if (sole != nullptr) {
    sole->info_hash = info_hash;
  }
}

void memory_disk_io::clear_torrent(std::string const& info_hash) {
  std::lock_guard<std::mutex> lock(m_mutex);
  for (auto it = m_torrents.begin(); it != m_torrents.end();) {
    if (it->second && it->second->info_hash == info_hash) {
      it = m_torrents.erase(it);
    } else {
      ++it;
    }
  }
}

// ============================================================================
// async_write - Store piece data in memory
// ============================================================================

bool memory_disk_io::async_write(
    lt::storage_index_t storage, lt::peer_request const &r, char const *buf,
    std::shared_ptr<lt::disk_observer> /* o */,
    std::function<void(lt::storage_error const &)> handler,
    lt::disk_job_flags_t /* flags */) {

  auto st = get_storage(storage);
  if (!st) {

    handler(lt::storage_error(
        lt::error_code(boost::system::errc::no_such_file_or_directory,
                       boost::system::generic_category())));
    return false;
  }

  {
    std::lock_guard<std::mutex> lock(st->mutex);

    auto &piece_data = st->pieces[r.piece];

    // Ensure piece buffer is large enough
    size_t const required_size =
        static_cast<size_t>(r.start) + static_cast<size_t>(r.length);
    if (piece_data.size() < required_size) {
      piece_data.resize(required_size);
    }

    // Copy data to memory
    std::memcpy(piece_data.data() + r.start, buf,
                static_cast<size_t>(r.length));
    m_total_write += r.length;
  }

  // Notify completion (no error) asynchronously
  boost::asio::post(m_ioc, [handler]() { handler(lt::storage_error()); });

  return false; // Not blocking - write queue not full
}

// ============================================================================
// async_read - Read piece data from memory
// ============================================================================

void memory_disk_io::async_read(
    lt::storage_index_t storage, lt::peer_request const &r,
    std::function<void(lt::disk_buffer_holder, lt::storage_error const &)>
        handler,
    lt::disk_job_flags_t /* flags */) {

  auto st = get_storage(storage);
  if (!st) {

    handler(lt::disk_buffer_holder(),
            lt::storage_error(
                lt::error_code(boost::system::errc::no_such_file_or_directory,
                               boost::system::generic_category())));
    return;
  }

  std::vector<char> result;
  {
    std::lock_guard<std::mutex> lock(st->mutex);

    auto it = st->pieces.find(r.piece);
    if (it == st->pieces.end()) {

      handler(lt::disk_buffer_holder(),
              lt::storage_error(
                  lt::error_code(boost::system::errc::no_such_file_or_directory,
                                 boost::system::generic_category())));
      return;
    }

    auto const &piece_data = it->second;
    size_t const start = static_cast<size_t>(r.start);
    size_t const length = static_cast<size_t>(r.length);

    if (piece_data.size() < start + length) {

      handler(lt::disk_buffer_holder(),
              lt::storage_error(
                  lt::error_code(boost::system::errc::no_such_file_or_directory,
                                 boost::system::generic_category())));
      return;
    }

    // Copy data out while holding lock
    result.assign(piece_data.begin() + start,
                  piece_data.begin() + start + length);
    m_total_read += r.length;
  }

  // Create buffer holder and copy data
  // Note: we allocate exact size needed, not fixed 16KB
  char *buf = new char[result.size()];
  std::memcpy(buf, result.data(), result.size());

#if LIBTORRENT_VERSION_NUM >= 20100
  lt::disk_buffer_holder holder(*this, buf);
#else
  lt::disk_buffer_holder holder(*this, buf, static_cast<int>(result.size()));
#endif

  boost::asio::post(m_ioc, [handler, h = std::move(holder)]() mutable {
    handler(std::move(h), lt::storage_error());
  });
}

// ============================================================================
// async_hash - Compute SHA-1 hash of piece from memory
// ============================================================================

void memory_disk_io::async_hash(
    lt::storage_index_t storage, lt::piece_index_t piece,
    lt::span<lt::sha256_hash> v2, lt::disk_job_flags_t flags,
    std::function<void(lt::piece_index_t, lt::sha1_hash const &,
                       lt::storage_error const &)>
        handler) {
  auto st = get_storage(storage);
  if (!st) {
    boost::asio::post(m_ioc, [handler, piece]() {
      handler(piece, lt::sha1_hash(),
              lt::storage_error(
                  lt::error_code(boost::system::errc::no_such_file_or_directory,
                                 boost::system::generic_category())));
    });
    return;
  }

  lt::sha1_hash hash;
  {
    std::lock_guard<std::mutex> lock(st->mutex);

    auto it = st->pieces.find(piece);
    if (it == st->pieces.end()) {
      // Piece not in memory - that's an error
      boost::asio::post(m_ioc, [handler, piece]() {
        handler(piece, lt::sha1_hash(),
                lt::storage_error(lt::error_code(
                    boost::system::errc::no_such_file_or_directory,
                    boost::system::generic_category())));
      });
      return;
    }

    auto const &piece_data = it->second;

    // Always compute SHA-1 hash (libtorrent expects a valid sha1_hash for v1 torrents)
    unsigned char sha1_result[20];
    SHA1(reinterpret_cast<const unsigned char *>(piece_data.data()),
         piece_data.size(), sha1_result);
    // Copy to libtorrent's sha1_hash format
    std::memcpy(hash.data(), sha1_result, 20);

    // Fill the v2 span with per-block (BEP 52: 16 KiB blocks) SHA-256 leaf
    // hashes. The previous implementation ignored the span entirely, so a
    // hybrid torrent's v2 verification always compared against zero hashes
    // and every piece failed. Blocks past the stored data (tail padding of
    // the last piece) are the merkle zero hash, matching how complete
    // per-piece trees are padded; a partial final block hashes only its
    // actual bytes.
    //
    // Each block input is additionally bounded by the piece's v2 file
    // extent (piece_size2): in padded layouts (hybrid multi-file) the
    // stored buffer is full-size and contains alignment padding after
    // the file data, but the merkle tree covers only file bytes —
    // hashing the padding zeros would never match. Blocks at or past
    // the extent are the merkle zero hash. The SHA-1 above deliberately
    // stays over the full logical piece buffer.
    auto const extent = [&]() -> std::size_t {
      auto const file_extent = v2_file_extent(*st, static_cast<int32_t>(piece));
      return file_extent == 0 ? piece_data.size()
                               : std::min(piece_data.size(), file_extent);
    }();
    for (int i = 0; i < v2.size(); ++i) {
      auto const offset =
          static_cast<std::size_t>(i) * static_cast<std::size_t>(lt::default_block_size);
      lt::sha256_hash block_hash;
      if (offset < extent) {
        auto const len = std::min(extent - offset,
                                  static_cast<std::size_t>(lt::default_block_size));
        unsigned char sha256_result[32];
        SHA256(reinterpret_cast<const unsigned char *>(piece_data.data() + offset),
               len, sha256_result);
        std::memcpy(block_hash.data(), sha256_result, 32);
      }
      v2[i] = block_hash;
    }
  }

  boost::asio::post(m_ioc, [handler, piece, hash]() {
    handler(piece, hash, lt::storage_error());
  });
}

void memory_disk_io::async_hash2(
    lt::storage_index_t storage, lt::piece_index_t piece,
    int offset, lt::disk_job_flags_t /* flags */,
    std::function<void(lt::piece_index_t, lt::sha256_hash const &,
                       lt::storage_error const &)>
        handler) {
  // V2 (BEP 52) block hash: SHA-256 over the single 16 KiB block starting
  // at `offset`. Returning a zero hash as success (the previous stub) made
  // every v2 piece fail verification forever in memory-only mode; hashing
  // the whole remainder of the piece also fails for any piece length
  // above one block.
  auto st = get_storage(storage);
  lt::sha256_hash hash;
  bool found = false;
  if (st) {
    std::lock_guard<std::mutex> lock(st->mutex);
    auto it = st->pieces.find(piece);
    if (it != st->pieces.end()) {
      auto const& piece_data = it->second;
      auto const begin =
          static_cast<size_t>(offset > 0 ? offset : 0);
      // Bound by the v2 file extent as in async_hash: blocks in the
      // alignment padding after the file data are merkle zero hashes,
      // not hashes of the stored padding bytes. A begin past the
      // stored buffer is still "not found".
      auto const file_extent = v2_file_extent(*st, static_cast<int32_t>(piece));
      auto const extent = file_extent == 0
          ? piece_data.size()
          : std::min(piece_data.size(), file_extent);
      if (begin <= piece_data.size()) {
        if (begin < extent) {
          size_t const block_len = std::min(
              extent - begin, static_cast<size_t>(lt::default_block_size));
          unsigned char sha256_result[32];
          SHA256(reinterpret_cast<const unsigned char*>(piece_data.data() + begin),
                 block_len, sha256_result);
          std::memcpy(hash.data(), sha256_result, 32);
        }
        found = true;
      }
    }
  }

  boost::asio::post(m_ioc, [handler, piece, hash, found]() {
    if (!found) {
      handler(piece, lt::sha256_hash(),
              lt::storage_error(lt::error_code(
                  boost::system::errc::no_such_file_or_directory,
                  boost::system::generic_category())));
      return;
    }
    handler(piece, hash, lt::storage_error());
  });
}

// ============================================================================
// File operations - mostly no-ops for memory storage
// ============================================================================

void memory_disk_io::async_move_storage(
    lt::storage_index_t /* storage */, std::string p,
    lt::move_flags_t /* flags */,
    std::function<void(lt::status_t, std::string const &,
                       lt::storage_error const &)>
        handler) {
  // No-op for memory storage
  boost::asio::post(m_ioc, [handler, p = std::move(p)]() {
#if LIBTORRENT_VERSION_NUM >= 20100
    handler(lt::status_t{}, p, lt::storage_error());
#else
    handler(lt::status_t::no_error, p, lt::storage_error());
#endif
  });
}

void memory_disk_io::async_release_files(lt::storage_index_t /* storage */,
                                         std::function<void()> handler) {
  if (handler) {
    boost::asio::post(m_ioc, handler);
  }
}

void memory_disk_io::async_check_files(
    lt::storage_index_t /* storage */,
    lt::add_torrent_params const * /* resume_data */,
    lt::aux::vector<std::string, lt::file_index_t> /* links */,
    std::function<void(lt::status_t, lt::storage_error const &)> handler) {
  // For memory storage, always report no pieces (fresh start)
  boost::asio::post(m_ioc, [handler]() {
#if LIBTORRENT_VERSION_NUM >= 20100
    handler(lt::status_t{}, lt::storage_error());
#else
    handler(lt::status_t::no_error, lt::storage_error());
#endif
  });
}

void memory_disk_io::async_stop_torrent(lt::storage_index_t /* storage */,
                                        std::function<void()> handler) {
  if (handler) {
    boost::asio::post(m_ioc, handler);
  }
}

void memory_disk_io::async_rename_file(
    lt::storage_index_t /* storage */, lt::file_index_t index, std::string name,
    std::function<void(std::string const &, lt::file_index_t,
                       lt::storage_error const &)>
        handler) {
  // No-op for memory storage
  boost::asio::post(m_ioc, [handler, name = std::move(name), index]() {
    handler(name, index, lt::storage_error());
  });
}

void memory_disk_io::async_delete_files(
    lt::storage_index_t storage, lt::remove_flags_t /* options */,
    std::function<void(lt::storage_error const &)> handler) {
  // Clear all pieces for this torrent
  auto st = get_storage(storage);
  if (st) {
    std::lock_guard<std::mutex> lock(st->mutex);
    st->pieces.clear();
  }

  boost::asio::post(m_ioc, [handler]() { handler(lt::storage_error()); });
}

void memory_disk_io::async_set_file_priority(
    lt::storage_index_t /* storage */,
    lt::aux::vector<lt::download_priority_t, lt::file_index_t> prio,
    std::function<
        void(lt::storage_error const &,
             lt::aux::vector<lt::download_priority_t, lt::file_index_t>)>
        handler) {
  // No-op for memory storage - priorities don't affect storage
  boost::asio::post(m_ioc, [handler, prio = std::move(prio)]() {
    handler(lt::storage_error(), prio);
  });
}

void memory_disk_io::async_clear_piece(
    lt::storage_index_t storage, lt::piece_index_t index,
    std::function<void(lt::piece_index_t)> handler) {
  auto st = get_storage(storage);
  if (st) {
    std::lock_guard<std::mutex> lock(st->mutex);
    st->pieces.erase(index);
  }

  boost::asio::post(m_ioc, [handler, index]() { handler(index); });
}

// ============================================================================
// Stats and control
// ============================================================================

void memory_disk_io::update_stats_counters(lt::counters & /* c */) const {
  // Could add memory usage stats here if needed
}

std::vector<lt::open_file_state>
memory_disk_io::get_status(lt::storage_index_t) const {
  // No open files for memory storage
  return {};
}

void memory_disk_io::abort(bool /* wait */) {
  // Nothing to abort
}

void memory_disk_io::submit_jobs() {
  // Jobs are processed immediately
}

void memory_disk_io::settings_updated() {
  // No settings to update
}

// ============================================================================
// Factory function
// ============================================================================

std::unique_ptr<lt::disk_interface>
memory_disk_io_constructor(lt::io_context &ioc,
                           lt::settings_interface const & /* settings */,
                           lt::counters &counters) {

  return std::make_unique<memory_disk_io>(ioc, counters);
}

std::unique_ptr<lt::disk_interface>
memory_disk_io_constructor_for_binding(
    lt::io_context &ioc,
    lt::settings_interface const & /* settings */,
    lt::counters &counters,
    memory_session_binding_ptr const &binding) {
  auto io = std::make_unique<memory_disk_io>(ioc, counters);
  if (binding) {
    std::lock_guard<std::mutex> lock(binding->mutex);
    binding->token = io->session_token();
  }
  return io;
}

void memory_label_storage_for_token(uint64_t token,
                                    std::string const &info_hash) {
  std::lock_guard<std::mutex> lock(g_dio_mutex);
  if (auto* instance = find_instance_for_token(token)) {
    instance->label_unlabeled_storage_if_unambiguous(info_hash);
  }
}

void memory_clear_torrent_for_token(uint64_t token,
                                    std::string const &info_hash) {
  std::lock_guard<std::mutex> lock(g_dio_mutex);
  if (auto* instance = find_instance_for_token(token)) {
    instance->clear_torrent(info_hash);
  }
}

// Runs `fn` with the complete-piece bytes while the global and storage
// locks are held, or returns false when the piece is not complete (still
// downloading, cleared, wrong session, or unknown token). Scoped to the
// caller's own session instance: searching every live session by hash
// alone let session A's verified-piece alert be served another session's
// copy — which may be partial, unverified, or hash-failed bytes for the
// same torrent. Token 0 (disk-backed) and unknown tokens never match.
// Within the owning session, only a complete piece counts: stored size
// equals the logical expected piece size — or, for v2-only storage, the
// file-bounded piece size: v2 pieces are file-aligned, so a verified
// piece may be stored with only its file bytes and no virtual alignment
// padding. v1/hybrid buffers are padded to logical size and keep the
// strict requirement.
template <typename Fn>
static bool with_complete_piece(uint64_t token, rust::Str info_hash,
                                int32_t piece, Fn&& fn) {
  std::string requested_hash(info_hash.data(), info_hash.size());
  std::lock_guard<std::mutex> lock(g_dio_mutex);
  auto* instance = find_instance_for_token(token);
  if (instance == nullptr) return false;
  for (auto& st : instance->get_all_storages()) {
    if (!st || st->info_hash != requested_hash) continue;
    auto const expected = expected_piece_size(*st, piece);
    if (expected == 0) continue;
    auto const v2_expected =
        st->v2_only ? v2_file_extent(*st, piece) : 0;
    std::lock_guard<std::mutex> slock(st->mutex);
    auto it = st->pieces.find(lt::piece_index_t(piece));
    if (it != st->pieces.end() &&
        (it->second.size() == expected ||
         (v2_expected != 0 && it->second.size() == v2_expected))) {
      fn(it->second);
      return true;
    }
  }
  return false;
}

// Size of the complete piece, or -1 when absent/incomplete. Split from
// the copy so the Rust side preallocates its buffer exactly once: a
// `rust::Vec` has no resize(), so filling the returned Vec in C++ meant
// a per-byte push_back loop (measured ~12x slower than memcpy at 4 MiB)
// while holding `g_dio_mutex` the whole time.
int32_t memory_piece_size_direct(uint64_t token, rust::Str info_hash,
                                 int32_t piece) {
  int32_t size = -1;
  with_complete_piece(token, info_hash, piece,
                      [&size](auto const& data) {
                        size = static_cast<int32_t>(data.size());
                      });
  return size;
}

// Copies min(piece size, out size) bytes into `out` (preallocated by the
// caller from `memory_piece_size_direct`) and returns the byte count, or
// 0 when the piece is absent/incomplete. A piece cleared or rewritten
// between the size and copy calls copies fewer bytes; the caller
// truncates to the returned count.
int32_t memory_copy_piece_direct(uint64_t token, rust::Str info_hash,
                                 int32_t piece, rust::Slice<uint8_t> out) {
  int32_t copied = 0;
  with_complete_piece(token, info_hash, piece,
                      [&copied, &out](auto const& data) {
                        auto const n = std::min(data.size(),
                                                static_cast<std::size_t>(out.size()));
                        std::memcpy(out.data(), data.data(), n);
                        copied = static_cast<int32_t>(n);
                      });
  return copied;
}

void memory_label_last_unlabeled_storage(uint64_t token, rust::Str info_hash) {
  std::string hash(info_hash.data(), info_hash.size());
  // Safety-net fallback for v2-only torrents whose storage somehow was
  // not labeled exactly at creation. Scoped to the caller's session
  // instance and applied only when exactly one unlabeled storage exists
  // there (see label_unlabeled_storage_if_unambiguous); callers gate on
  // the torrent having no v1 hash. Storage is normally labeled exactly
  // in new_torrent, so this should rarely fire. Token 0 is a no-op.
  memory_label_storage_for_token(token, hash);
}

void memory_clear_torrent(uint64_t token, rust::Str info_hash) {
  std::string hash(info_hash.data(), info_hash.size());
  // Scoped to the owning session instance: removing a torrent from
  // session A must not erase session B's storage for the same hash
  // (B's later reads/writes would fail against a missing storage index).
  memory_clear_torrent_for_token(token, hash);
}

MemoryStorageStats memory_storage_stats() {
  MemoryStorageStats stats;
  stats.total_bytes = 0;
  stats.total_pieces = 0;
  stats.total_read_bytes = 0;
  stats.total_write_bytes = 0;
  std::lock_guard<std::mutex> lock(g_dio_mutex);

  for (auto* instance : g_memory_disk_ios) {
    stats.total_read_bytes += static_cast<uint64_t>(instance->m_total_read.load());
    stats.total_write_bytes += static_cast<uint64_t>(instance->m_total_write.load());
    for (auto& st : instance->get_all_storages()) {
      if (!st) continue;
      MemoryStorageTorrentStats torrent_stats;
      torrent_stats.info_hash = rust::String(st->info_hash);
      {
        std::lock_guard<std::mutex> slock(st->mutex);
        torrent_stats.pieces = static_cast<uint64_t>(st->pieces.size());
        uint64_t bytes = 0;
        for (auto const& [piece, data] : st->pieces) {
          bytes += static_cast<uint64_t>(data.size());
        }
        torrent_stats.bytes = bytes;
      }
      stats.total_bytes += torrent_stats.bytes;
      stats.total_pieces += torrent_stats.pieces;
      stats.torrents.push_back(std::move(torrent_stats));
    }
  }

  return stats;
}

} // namespace libtorrent_wrapper
