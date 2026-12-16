#include "wrappers.hpp"
#include "7zip/Archive/7z/7zHandler.h"
#include "7zip/Common/RegisterCodec.h"
#include "7zip/Compress/BcjCoder.h"
#include "7zip/Compress/CopyCoder.h"
#include "7zip/Compress/Lzma2Decoder.h"
#include "7zip/Compress/LzmaDecoder.h"
#include "7zip/Compress/PpmdDecoder.h"
#include "7zip/Crypto/7zAes.h"
#include <mutex>

extern "C" {
    // Populates the CRC32 table that every header CRC check depends on.
    // CRC.cpp's static initializer is not enough: nothing references that
    // translation unit, so the linker drops it from the static library and
    // the table stays all-zero (every archive failed its signature CRC).
    void CrcGenerateTable(void);
}
#include "7zip/Archive/IArchive.h"
#include <string>
#include <vector>
#include <cstring>
#include "Common/StringConvert.h"
#include "Windows/PropVariant.h"
#include "7zip/Archive/7z/7zItem.h"
#include "7zip/PropID.h"

extern "C" {
    int rust_read_cb(void* ptr, void* buf, unsigned int size, unsigned int* processed);
    int rust_seek_cb(void* ptr, long long offset, unsigned int origin, unsigned long long* new_pos);
    int rust_write_cb(void* ctx, const void* buf, unsigned int size, unsigned int* processed);
}

STDMETHODIMP RustInStream::Read(void *data, UInt32 size, UInt32 *processedSize) Z7_COM7F_E
{
    if (processedSize) *processedSize = 0;
    return rust_read_cb(rust_reader_ptr, data, size, processedSize) == 0 ? S_OK : E_FAIL;
}

STDMETHODIMP RustInStream::Seek(Int64 offset, UInt32 seekOrigin, UInt64 *newPosition) Z7_COM7F_E
{
    unsigned long long pos = 0;
    int res = rust_seek_cb(rust_reader_ptr, offset, seekOrigin, &pos);
    if (res != 0) return E_FAIL;
    if (newPosition) *newPosition = pos;
    return S_OK;
}

class RustOutStream : public ISequentialOutStream, public CMyUnknownImp {
    void* ctx;
public:
    RustOutStream(void* c) : ctx(c) {}
    Z7_COM_UNKNOWN_IMP_1(ISequentialOutStream)
    Z7_COM7F_IMF(Write(const void *data, UInt32 size, UInt32 *processedSize));
    virtual ~RustOutStream() {}
};

STDMETHODIMP RustOutStream::Write(const void *data, UInt32 size, UInt32 *processedSize) Z7_COM7F_E {
    return rust_write_cb(ctx, data, size, processedSize) == 0 ? S_OK : E_FAIL;
}

// RustExtractCallback implementation
STDMETHODIMP RustExtractCallback::SetTotal(UInt64 /*total*/) Z7_COM7F_E { return S_OK; }
STDMETHODIMP RustExtractCallback::SetCompleted(const UInt64 * /*completeValue*/) Z7_COM7F_E { return S_OK; }
STDMETHODIMP RustExtractCallback::GetStream(UInt32 index, ISequentialOutStream **outStream, Int32 askExtractMode) Z7_COM7F_E {
    *outStream = NULL;
    if (index != targetIndex || askExtractMode != NArchive::NExtract::NAskMode::kExtract) {
        return S_OK;
    }
    // Create output stream wrapping our Rust writer
    RustOutStream *stream = new RustOutStream(rust_callback_ptr);
    if (!stream) return E_OUTOFMEMORY;

    CMyComPtr<ISequentialOutStream> streamPtr = stream;
    *outStream = streamPtr.Detach();

    return S_OK;
}
STDMETHODIMP RustExtractCallback::PrepareOperation(Int32 /*askExtractMode*/) Z7_COM7F_E { return S_OK; }
STDMETHODIMP RustExtractCallback::SetOperationResult(Int32 resultEOperationResult) Z7_COM7F_E {
    lastOperationResult = resultEOperationResult;
    return S_OK;
}
STDMETHODIMP RustExtractCallback::CryptoGetTextPassword(BSTR * /*password*/) Z7_COM7F_E { return E_NOTIMPL; }


namespace {

void *CreateCopyDecoder() { return (void *)(new NCompress::CCopyCoder()); }
void *CreateLzmaDecoder() { return (void *)(new NCompress::NLzma::CDecoder()); }
void *CreateLzma2Decoder() { return (void *)(new NCompress::NLzma2::CDecoder()); }
void *CreateBcjDecoder() {
    return (void *)(new NCompress::NBcj::CCoder2(z7_BranchConvSt_X86_Dec));
}
void *CreatePpmdDecoder() { return (void *)(new NCompress::NPpmd::CDecoder()); }
void *CreateAesDecoder() { return (void *)(new NCrypto::N7z::CDecoder()); }

// The SDK's *Register.cpp units self-register via static initializers,
// which the linker strips from a static archive when nothing references
// them — leaving CreateCoder with an empty registry and every extraction
// failing E_NOTIMPL (then flushed as a silent no-op). Register the codecs
// we compile explicitly instead. Delta and BCJ2 are intentionally not
// registered (no header-declared decoder class / multi-stream codec);
// archives using them fail with an unsupported-method error.
const CCodecInfo kCopyCodecInfo{CreateCopyDecoder, NULL, 0x0, "Copy", 1, false};
const CCodecInfo kLzmaCodecInfo{CreateLzmaDecoder, NULL, 0x030101, "LZMA", 1, false};
const CCodecInfo kLzma2CodecInfo{CreateLzma2Decoder, NULL, 0x21, "LZMA2", 1, false};
const CCodecInfo kBcjCodecInfo{CreateBcjDecoder, NULL, 0x03030103, "BCJ", 1, true};
const CCodecInfo kPpmdCodecInfo{CreatePpmdDecoder, NULL, 0x030401, "PPMD", 1, false};
const CCodecInfo kAesCodecInfo{CreateAesDecoder, NULL, 0x06F10701, "7zAES", 1, true};

void RegisterCodecsOnce() {
    static std::once_flag flag;
    std::call_once(flag, []() {
        RegisterCodec(&kCopyCodecInfo);
        RegisterCodec(&kLzmaCodecInfo);
        RegisterCodec(&kLzma2CodecInfo);
        RegisterCodec(&kBcjCodecInfo);
        RegisterCodec(&kPpmdCodecInfo);
        RegisterCodec(&kAesCodecInfo);
    });
}

} // namespace

namespace {
// Written by OpenArchive on failure so Rust callers can surface the real
// HRESULT instead of a generic "failed to open" (thread-local: OpenArchive
// is called from spawn_blocking workers, one open at a time per thread).
thread_local int32_t g_lastOpenArchiveError = 0;
} // namespace

int GetLastOpenArchiveError() { return g_lastOpenArchiveError; }

SevenZArchive* OpenArchive(void* rust_reader_ptr) {
    g_lastOpenArchiveError = 0;
    static std::once_flag crcInitFlag;
    std::call_once(crcInitFlag, []() { CrcGenerateTable(); });
    RegisterCodecsOnce();

    RustInStream* stream = new RustInStream(rust_reader_ptr);
    if (!stream) {
        g_lastOpenArchiveError = E_OUTOFMEMORY;
        return nullptr;
    }
    // Own the stream through a smart pointer from here on so every early
    // return releases it (previously a failed Open leaked both the stream
    // and the handler).
    CMyComPtr<IInStream> streamPtr = stream;

    // NArchive::N7z::CHandler is the 7z implementation
    NArchive::N7z::CHandler *specHandler = new NArchive::N7z::CHandler;
    CMyComPtr<IInArchive> archive = specHandler;

    const UInt64 scanSize = 1 << 23; // default

    const HRESULT openHr = archive->Open(streamPtr, &scanSize, NULL);
    if (openHr != S_OK) {
        g_lastOpenArchiveError = static_cast<int32_t>(openHr);
        return nullptr;
    }

    SevenZArchive* wrapper = new SevenZArchive();
    wrapper->archive = archive;
    wrapper->fileStream = streamPtr; // Keep reference
    return wrapper;
}

void CloseArchive(SevenZArchive* arch) {
    if (arch) {
        if (arch->archive) arch->archive->Close();
        delete arch;
    }
}

int ExtractEntry(SevenZArchive* arch, unsigned int index, void* rust_callback_ptr) {
    if (!arch || !arch->archive) return -1;

    const UInt32 indices[] = { index };

    RustExtractCallback* cb = new RustExtractCallback(rust_callback_ptr, index);
    CMyComPtr<IArchiveExtractCallback> cbPtr = cb;

    HRESULT hr = arch->archive->Extract(indices, 1, 0, cb);
    if (hr == S_OK && cb->lastOperationResult != 0) {
        // SDK reported a per-item failure (data error, wrong password,
        // unsupported method...) while returning S_OK overall. Surface it
        // as an error instead of claiming success with missing output.
        return -1000 - (int)cb->lastOperationResult;
    }
    return hr;
}

unsigned int GetArchiveItemCount(SevenZArchive* arch) {
    if (!arch || !arch->archive) return 0;
    UInt32 numItems = 0;
    arch->archive->GetNumberOfItems(&numItems);
    return numItems;
}

static UString NormalizeArchiveItemPath(const wchar_t* rawPath) {
    UString normalized(rawPath);
#ifdef _WIN32
    // On Windows the 7-Zip SDK maps stored '/' to '\' and stored '\' to
    // U+F05C (WCHAR_IN_FILE_NAME_BACKSLASH_REPLACEMENT, the "WSL scheme").
    // Undo both mappings in one pass so listing (`entries()`) and lookup
    // (`GetArchiveItemIndex`) share the exact same POSIX-canonical names
    // without colliding `a/b` with `a\b`.
    const unsigned len = normalized.Len();
    for (unsigned i = 0; i < len; i++) {
        wchar_t c = normalized[i];
        if (c == L'\\') {
            normalized.ReplaceOneCharAtPos(i, L'/');
        } else if (c == WCHAR_IN_FILE_NAME_BACKSLASH_REPLACEMENT) {
            normalized.ReplaceOneCharAtPos(i, L'\\');
        }
    }
#endif
    return normalized;
}

char* GetArchiveItemName(SevenZArchive* arch, unsigned int index) {
     if (!arch || !arch->archive) return nullptr;
    NWindows::NCOM::CPropVariant prop;
    if (arch->archive->GetProperty(index, kpidPath, &prop) != S_OK) return nullptr;
    if (prop.vt != VT_BSTR) return nullptr;

    // Convert BSTR (UTF-16) to UTF-8 without std::wstring
    if (!prop.bstrVal) return nullptr;

    UString normalized = NormalizeArchiveItemPath(prop.bstrVal);
    AString utf8Name = UnicodeStringToMultiByte(normalized, CP_UTF8);
    int size_needed = utf8Name.Len() + 1;

    char* str = (char*)malloc(size_needed);
    if (!str) return nullptr;
    std::memcpy(str, (const char*)utf8Name, size_needed);
    return str;
}

void FreeString(char* str) {
    if (str) free(str);
}

int IsArchiveItemFolder(SevenZArchive* arch, unsigned int index) {
     if (!arch || !arch->archive) return 0;
    NWindows::NCOM::CPropVariant prop;
    if (arch->archive->GetProperty(index, kpidIsDir, &prop) != S_OK) return 0;
    if (prop.vt == VT_BOOL) return prop.boolVal ? 1 : 0;
    return 0;
}

unsigned long long GetArchiveItemSize(SevenZArchive* arch, unsigned int index) {
      if (!arch || !arch->archive) return 0;
    NWindows::NCOM::CPropVariant prop;
    if (arch->archive->GetProperty(index, kpidSize, &prop) != S_OK) return 0;
    // Size can be VT_UI8, VT_UI4, or VT_EMPTY
    if (prop.vt == VT_UI8) return prop.uhVal.QuadPart;
    if (prop.vt == VT_UI4) return prop.ulVal;
    return 0;
}

int GetArchiveItemIndex(SevenZArchive* arch, const char* name) {
    if (!arch || !arch->archive || !name) return -1;

    // Convert UTF-8 name to UTF-16
    UString target = MultiByteToUnicodeString(name, CP_UTF8);

    UInt32 count = 0;
    arch->archive->GetNumberOfItems(&count);

    for (UInt32 i = 0; i < count; i++) {
        NWindows::NCOM::CPropVariant prop;
        if (arch->archive->GetProperty(i, kpidPath, &prop) == S_OK) {
            if (prop.vt == VT_BSTR && prop.bstrVal) {
                // Exact match after the same platform normalization used by GetArchiveItemName.
                if (target == NormalizeArchiveItemPath(prop.bstrVal)) {
                    return (int)i;
                }
            }
        }
    }
    return -1;
}
