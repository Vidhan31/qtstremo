set(VCPKG_TARGET_ARCHITECTURE x64)
set(VCPKG_CRT_LINKAGE dynamic)
set(VCPKG_LIBRARY_LINKAGE static)
set(VCPKG_BUILD_TYPE release)
# Note: /arch:AVX2 triggers an MSVC 14.52 codegen bug in libtorrent's
# ip_filter::empty() (emitting aligned vmovaps for an unaligned 0x1c-offset
# std::array<uint8_t, 16> inside std::set<_Tree_node>, causing 0xc0000005).
