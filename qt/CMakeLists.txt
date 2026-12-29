cmake_minimum_required(VERSION 3.28...4.4)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_SCAN_FOR_MODULES OFF)

set(CMAKE_TLS_VERIFY ON)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

# Strip empty entries and fall back to QT_DIR, CMAKE_PREFIX_PATH, or Distrobox/local Qt 6.12.
if(DEFINED CMAKE_PREFIX_PATH)
    list(REMOVE_ITEM CMAKE_PREFIX_PATH "")
endif()
if(NOT CMAKE_PREFIX_PATH)
    if(DEFINED ENV{QT_DIR} AND NOT "$ENV{QT_DIR}" STREQUAL "")
        list(APPEND CMAKE_PREFIX_PATH "$ENV{QT_DIR}")
    elseif(DEFINED ENV{CMAKE_PREFIX_PATH} AND NOT "$ENV{CMAKE_PREFIX_PATH}" STREQUAL "")
        list(APPEND CMAKE_PREFIX_PATH "$ENV{CMAKE_PREFIX_PATH}")
    elseif(EXISTS "/opt/qt/6.12.1/gcc_64")
        list(APPEND CMAKE_PREFIX_PATH "/opt/qt/6.12.1/gcc_64")
    elseif(EXISTS "$ENV{HOME}/Qt/6.12.1/gcc_64")
        list(APPEND CMAKE_PREFIX_PATH "$ENV{HOME}/Qt/6.12.1/gcc_64")
    elseif(EXISTS "$ENV{HOME}/Qt/6.12.0/gcc_64")
        list(APPEND CMAKE_PREFIX_PATH "$ENV{HOME}/Qt/6.12.0/gcc_64")
    endif()
endif()

project(StremioQt VERSION 1.0.6 LANGUAGES C CXX)

option(STREMIO_QT_WERROR "Treat compiler warnings as errors for first-party C++ targets" ON)
# Compile QML to C++ with the QML type compiler (qmltc, tech preview in
# Qt 6.12). OFF by default: generated code needs Qt private headers/libs
# and the root type cannot be instantiated from C++ yet (see the
# QT_QML_SKIP_TYPE_COMPILER note on Main.qml below). Turning this on
# verifies the QML compiles under qmltc and is the prerequisite step
# for using generated types from C++ once Qt exports the missing
# private symbols.
option(STREMIO_ENABLE_QMLTC "Compile QML files with qmltc (experimental)" OFF)
option(STREMIO_ENABLE_QML_DEBUG "Enable QML debugging and hot reload via qmlpreview (dev only; opens a debug port)" OFF)
option(ENABLE_CLANG_TIDY "Enable clang-tidy static analysis on first-party targets" OFF)
option(ENABLE_LTO "Enable parallel/thin Link-Time Optimization for release targets" ON)
set(_stremio_default_mimalloc OFF)
if(CMAKE_BUILD_TYPE STREQUAL "Release")
    set(_stremio_default_mimalloc ON)
endif()
option(STREMIO_MIMALLOC "Use mimalloc for Rust allocations in qt-bridge; OFF uses the system allocator" ${_stremio_default_mimalloc})
set(_stremio_default_libmpv_gl OFF)
if(UNIX AND NOT APPLE)
    set(_stremio_default_libmpv_gl ON)
endif()
option(STREMIO_ENABLE_LIBMPV_GL "Enable embedded libmpv OpenGL/EGL video rendering backend" ${_stremio_default_libmpv_gl})

set(_stremio_default_libmpv_d3d11 OFF)
if(WIN32)
    set(_stremio_default_libmpv_d3d11 ON)
endif()
option(STREMIO_ENABLE_LIBMPV_D3D11 "Enable embedded libmpv Direct3D 11 video rendering backend" ${_stremio_default_libmpv_d3d11})

if(STREMIO_ENABLE_LIBMPV_GL AND STREMIO_ENABLE_LIBMPV_D3D11)
    message(FATAL_ERROR "Enable only one of STREMIO_ENABLE_LIBMPV_GL and STREMIO_ENABLE_LIBMPV_D3D11")
endif()

set(_stremio_has_libmpv OFF)
if(STREMIO_ENABLE_LIBMPV_GL OR STREMIO_ENABLE_LIBMPV_D3D11)
    set(_stremio_has_libmpv ON)
endif()

set(CMAKE_INSTALL_RPATH "$ORIGIN:$ORIGIN/../lib:$ORIGIN/lib")
set(CMAKE_BUILD_WITH_INSTALL_RPATH FALSE)
set(CMAKE_INSTALL_RPATH_USE_LINK_PATH TRUE)
set(CMAKE_RUNTIME_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}")

set(_stremio_qt_components
    Gui
    Qml
    Quick
    QuickLayouts
    QuickTemplates2
    Svg
    ShaderTools
)
set(_stremio_qmltc_libs "")
if(STREMIO_ENABLE_QMLTC)
    # qmltc-generated code includes <private/...> headers from these
    # modules (per the QML type compiler "Known Limitations", apps must
    # link the private libraries of the modules they use).
    list(APPEND _stremio_qt_components
        QmlPrivate
        QuickPrivate
        QuickLayoutsPrivate
        QuickTemplates2Private
        QuickDialogs2
        QuickDialogs2Private
        QuickDialogs2UtilsPrivate
    )
    set(_stremio_qmltc_libs
        Qt6::QmlPrivate
        Qt6::QuickPrivate
        Qt6::QuickLayoutsPrivate
        Qt6::QuickTemplates2Private
        Qt6::QuickDialogs2
        Qt6::QuickDialogs2Private
        Qt6::QuickDialogs2UtilsPrivate
    )
endif()
find_package(Qt6 6.12 REQUIRED COMPONENTS ${_stremio_qt_components})
if(_stremio_has_libmpv)
    # Needed only for QRhiSwapChain::currentPixelSize() via <rhi/qrhi.h>;
    # QQuickWindow::swapChain() itself is public in Qt 6.12.
    find_package(Qt6 6.12 REQUIRED COMPONENTS GuiPrivate)
endif()
if(UNIX AND NOT APPLE)
    find_package(Qt6 6.12 QUIET COMPONENTS WaylandClientPrivate)
    find_package(Qt6 6.12 QUIET COMPONENTS DBus)
    if(NOT _stremio_has_libmpv)
        find_package(Qt6 6.12 QUIET COMPONENTS GuiPrivate)
    endif()
endif()
qt_standard_project_setup(REQUIRES 6.12)

include(cmake/CompilerFlags.cmake)
include(FetchContent)

# Fetch Corrosion (CMake <-> Cargo integration)
FetchContent_Declare(
    Corrosion
    GIT_REPOSITORY https://github.com/corrosion-rs/corrosion.git
    GIT_TAG        v0.6.0
    GIT_SHALLOW    TRUE
)
FetchContent_MakeAvailable(Corrosion)

# CMake drives Cargo for the Rust bridge crate while sharing the workspace Cargo.lock and target/.
# CMake is the build authority for Cargo features too: STREMIO_MIMALLOC=ON
# enables qt-bridge's optional `mimalloc` feature; OFF leaves the system allocator.
set(_stremio_qt_bridge_features "")
if(STREMIO_MIMALLOC)
    set(_stremio_qt_bridge_features FEATURES mimalloc)
endif()

set(STREMIO_CARGO_PROFILE "" CACHE STRING "Optional Cargo profile override for Corrosion (e.g. dev, release)")
set(_stremio_qt_bridge_profile "")
if(NOT STREMIO_CARGO_PROFILE STREQUAL "")
    set(_stremio_qt_bridge_profile PROFILE "${STREMIO_CARGO_PROFILE}")
endif()

corrosion_import_crate(
    MANIFEST_PATH "${CMAKE_CURRENT_SOURCE_DIR}/../Cargo.toml"
    CRATES qt-bridge
    LOCKED
    ${_stremio_qt_bridge_features}
    ${_stremio_qt_bridge_profile}
)

corrosion_add_cxxbridge(qt_bridge_cxx
    CRATE qt_bridge
    FILES lib.rs
)

target_include_directories(qt_bridge_cxx
    PRIVATE
        ${CMAKE_CURRENT_SOURCE_DIR}/src
)

set_target_properties(qt_bridge_cxx qt_bridge PROPERTIES
    LINK_INTERFACE_MULTIPLICITY 2
)

# Corrosion propagates Rust std native-static-libs, but not native dependencies
# emitted by workspace build scripts (libtorrent-sys/vcpkg).
set(STREMIO_RUST_NATIVE_LIBS "")
if(UNIX AND NOT APPLE)
    set(_stremio_vcpkg_triplet "$ENV{VCPKGRS_TRIPLET}")
    if(_stremio_vcpkg_triplet STREQUAL "")
        set(_stremio_vcpkg_triplet "x64-linux-release")
    endif()
    set(_stremio_vcpkg_lib_dir "")
    if(DEFINED ENV{VCPKG_INSTALLED_DIR} AND EXISTS "$ENV{VCPKG_INSTALLED_DIR}/${_stremio_vcpkg_triplet}/lib")
        set(_stremio_vcpkg_lib_dir "$ENV{VCPKG_INSTALLED_DIR}/${_stremio_vcpkg_triplet}/lib")
    elseif(EXISTS "/opt/vcpkg/installed/${_stremio_vcpkg_triplet}/lib")
        set(_stremio_vcpkg_lib_dir "/opt/vcpkg/installed/${_stremio_vcpkg_triplet}/lib")
    endif()

    if(STREMIO_ENABLE_LIBMPV_GL)
        find_package(PkgConfig REQUIRED)
        set(_stremio_saved_pkg_config_path "$ENV{PKG_CONFIG_PATH}")
        set(_stremio_mpv_pkgconfig_dir "")
        if(DEFINED ENV{STREMIO_MPV_DIR} AND EXISTS "$ENV{STREMIO_MPV_DIR}/lib/pkgconfig")
            set(_stremio_mpv_pkgconfig_dir "$ENV{STREMIO_MPV_DIR}/lib/pkgconfig")
        elseif(EXISTS "/opt/stremio-mpv/lib/pkgconfig")
            set(_stremio_mpv_pkgconfig_dir "/opt/stremio-mpv/lib/pkgconfig")
        endif()
        if(NOT _stremio_mpv_pkgconfig_dir STREQUAL "")
            if(_stremio_saved_pkg_config_path STREQUAL "")
                set(ENV{PKG_CONFIG_PATH} "${_stremio_mpv_pkgconfig_dir}")
            else()
                set(ENV{PKG_CONFIG_PATH} "${_stremio_mpv_pkgconfig_dir}:${_stremio_saved_pkg_config_path}")
            endif()
        endif()
        pkg_check_modules(STREMIO_MPV REQUIRED IMPORTED_TARGET "mpv>=2.7.0")
        set(ENV{PKG_CONFIG_PATH} "${_stremio_saved_pkg_config_path}")
        unset(_stremio_saved_pkg_config_path)
        unset(_stremio_mpv_pkgconfig_dir)

        set(_stremio_mpv_has_headers FALSE)
        foreach(_mpv_inc_dir IN LISTS STREMIO_MPV_INCLUDE_DIRS)
            if(EXISTS "${_mpv_inc_dir}/mpv/client.h" AND EXISTS "${_mpv_inc_dir}/mpv/render_gl.h")
                set(_stremio_mpv_has_headers TRUE)
                break()
            endif()
        endforeach()
        if(NOT _stremio_mpv_has_headers)
            message(FATAL_ERROR "libmpv pkg-config target found (dirs: ${STREMIO_MPV_INCLUDE_DIRS}), but mpv/client.h and mpv/render_gl.h are missing")
        endif()
        unset(_stremio_mpv_has_headers)
        unset(_mpv_inc_dir)

        list(APPEND STREMIO_RUST_NATIVE_LIBS PkgConfig::STREMIO_MPV)
    endif()

    if(NOT _stremio_vcpkg_lib_dir STREQUAL "")
        foreach(_vcpkg_lib IN ITEMS
            torrent-rasterbar
            ssl
            crypto
            boost_random
            boost_container
            boost_date_time
            boost_chrono
            boost_context
        )
            find_library(_found_${_vcpkg_lib}
                NAMES ${_vcpkg_lib}
                PATHS "${_stremio_vcpkg_lib_dir}"
                NO_DEFAULT_PATH
                REQUIRED
            )
            list(APPEND STREMIO_RUST_NATIVE_LIBS "${_found_${_vcpkg_lib}}")
        endforeach()
    else()
        find_package(PkgConfig REQUIRED)
        pkg_check_modules(STREMIO_LIBTORRENT REQUIRED IMPORTED_TARGET libtorrent-rasterbar)
        list(APPEND STREMIO_RUST_NATIVE_LIBS PkgConfig::STREMIO_LIBTORRENT)
    endif()
elseif(WIN32)
    set(_stremio_vcpkg_triplet "$ENV{VCPKGRS_TRIPLET}")
    if(_stremio_vcpkg_triplet STREQUAL "")
        set(_stremio_vcpkg_triplet "x64-windows-static-md")
    endif()
    if(DEFINED ENV{VCPKG_INSTALLED_DIR} AND EXISTS "$ENV{VCPKG_INSTALLED_DIR}/${_stremio_vcpkg_triplet}/lib")
        set(_stremio_vcpkg_lib_dir "$ENV{VCPKG_INSTALLED_DIR}/${_stremio_vcpkg_triplet}/lib")
        foreach(_vcpkg_lib IN ITEMS torrent-rasterbar libssl libcrypto)
            find_library(_found_${_vcpkg_lib}
                NAMES ${_vcpkg_lib}
                PATHS "${_stremio_vcpkg_lib_dir}"
                NO_DEFAULT_PATH
            )
            if(_found_${_vcpkg_lib})
                list(APPEND STREMIO_RUST_NATIVE_LIBS "${_found_${_vcpkg_lib}}")
            endif()
        endforeach()
    endif()
    if(STREMIO_ENABLE_LIBMPV_D3D11)
        set(_stremio_mpv_dir "")
        if(DEFINED STREMIO_MPV_DIR AND NOT "${STREMIO_MPV_DIR}" STREQUAL "")
            set(_stremio_mpv_dir "${STREMIO_MPV_DIR}")
        elseif(DEFINED ENV{STREMIO_MPV_DIR} AND NOT "$ENV{STREMIO_MPV_DIR}" STREQUAL "")
            set(_stremio_mpv_dir "$ENV{STREMIO_MPV_DIR}")
        else()
            set(_stremio_mpv_dir "${CMAKE_CURRENT_SOURCE_DIR}/../dist/mpv/windows-x86_64-dynamic")
        endif()

        find_path(STREMIO_MPV_INCLUDE_DIR
            NAMES mpv/render_d3d11.h
            PATHS "${_stremio_mpv_dir}"
            PATH_SUFFIXES include
            NO_DEFAULT_PATH
        )
        if(NOT STREMIO_MPV_INCLUDE_DIR
           OR NOT EXISTS "${STREMIO_MPV_INCLUDE_DIR}/mpv/client.h"
           OR NOT EXISTS "${STREMIO_MPV_INCLUDE_DIR}/mpv/render.h"
           OR NOT EXISTS "${STREMIO_MPV_INCLUDE_DIR}/mpv/render_d3d11.h")
            message(FATAL_ERROR "Windows libmpv headers (client.h, render.h, render_d3d11.h) not found under '${_stremio_mpv_dir}'. Run scripts/fetch-mpv-windows.ps1 or set STREMIO_MPV_DIR.")
        endif()

        file(READ "${STREMIO_MPV_INCLUDE_DIR}/mpv/client.h" _stremio_mpv_client_h)
        if(_stremio_mpv_client_h MATCHES "MPV_CLIENT_API_VERSION[ \t]+MPV_MAKE_VERSION\\(([0-9]+),[ \t]*([0-9]+)\\)")
            set(_stremio_mpv_api_major "${CMAKE_MATCH_1}")
            set(_stremio_mpv_api_minor "${CMAKE_MATCH_2}")
            if(_stremio_mpv_api_major LESS 2 OR (_stremio_mpv_api_major EQUAL 2 AND _stremio_mpv_api_minor LESS 7))
                message(FATAL_ERROR "libmpv Client API ${_stremio_mpv_api_major}.${_stremio_mpv_api_minor} is too old; 2.7+ is required for D3D11 + gpu-next.")
            endif()
            unset(_stremio_mpv_api_major)
            unset(_stremio_mpv_api_minor)
        else()
            message(FATAL_ERROR "Could not determine MPV_CLIENT_API_VERSION from ${STREMIO_MPV_INCLUDE_DIR}/mpv/client.h")
        endif()
        unset(_stremio_mpv_client_h)

        find_library(STREMIO_MPV_LIB
            NAMES mpv
            PATHS "${_stremio_mpv_dir}"
            PATH_SUFFIXES lib
            NO_DEFAULT_PATH
            REQUIRED
        )
        find_file(STREMIO_MPV_DLL
            NAMES libmpv-2.dll
            PATHS "${_stremio_mpv_dir}"
            PATH_SUFFIXES bin
            NO_DEFAULT_PATH
            REQUIRED
        )
        unset(_stremio_mpv_dir)

        list(APPEND STREMIO_RUST_NATIVE_LIBS
            "${STREMIO_MPV_LIB}"
            d3d11
        )
    endif()
    list(APPEND STREMIO_RUST_NATIVE_LIBS
        dxgi
        crypt32
        user32
        gdi32
        advapi32
        iphlpapi
        dbghelp
    )
endif()

if(ENABLE_CLANG_TIDY)
    find_program(CLANG_TIDY_EXE NAMES clang-tidy-22 clang-tidy-21 clang-tidy-20 clang-tidy-19 clang-tidy-18 clang-tidy)
    if(CLANG_TIDY_EXE)
        set(CMAKE_CXX_CLANG_TIDY "${CLANG_TIDY_EXE}")
        message(STATUS "clang-tidy static analysis enabled: ${CLANG_TIDY_EXE}")
    else()
        message(FATAL_ERROR "ENABLE_CLANG_TIDY is ON but clang-tidy was not found")
    endif()
endif()

if(STREMIO_QT_WERROR)
    set(CMAKE_COMPILE_WARNING_AS_ERROR ON)
endif()

# Keep Corrosion-generated CXX glue free of strict first-party clang-tidy/werror overrides.
set_target_properties(qt_bridge_cxx PROPERTIES
    COMPILE_WARNING_AS_ERROR OFF
    CXX_CLANG_TIDY ""
    C_CLANG_TIDY ""
)

set(STREMIO_QML_FILES
    src/ui/Main.qml
    src/ui/theme/Theme.qml
    src/ui/a11y/A11y.qml
    src/ui/a11y/DialogShell.qml
    src/ui/a11y/PageState.qml
    src/ui/components/AddonDetailsDialog.qml
    src/ui/components/AppAvatar.qml
    src/ui/components/AppBadge.qml
    src/ui/components/AppBanner.qml
    src/ui/components/AppBusyIndicator.qml
    src/ui/components/AppButton.qml
    src/ui/components/AppCheckBox.qml
    src/ui/components/AppChip.qml
    src/ui/components/AppComboBox.qml
    src/ui/components/AppEyebrow.qml
    src/ui/components/AppIcon.qml
    src/ui/components/AppIconButton.qml
    src/ui/components/AppInfoTooltip.qml
    src/ui/components/AppRadioButton.qml
    src/ui/components/AppScrollBar.qml
    src/ui/components/AppStepper.qml
    src/ui/components/AppSwitch.qml
    src/ui/components/AppTextField.qml
    src/ui/components/BoardSkeleton.qml
    src/ui/components/CatalogCustomizationDialog.qml
    src/ui/components/CatalogCustomizationPane.qml
    src/ui/components/CatalogShelf.qml
    src/ui/components/CustomTitleBar.qml
    src/ui/components/DetailsSkeleton.qml
    src/ui/components/DiscoverSkeleton.qml
    src/ui/components/MediaCard.qml
    src/ui/components/MetaPreviewPane.qml
    src/ui/components/NavRail.qml
    src/ui/components/NavRailButton.qml
    src/ui/components/DeleteAccountDialog.qml
    src/ui/components/PasswordResetDialog.qml
    src/ui/components/PopupPanel.qml
    src/ui/components/ProfilePickerView.qml
    src/ui/components/RoundedImage.qml
    src/ui/components/RowButtonBackground.qml
    src/ui/components/SettingsCard.qml
    src/ui/components/SettingsRow.qml
    src/ui/components/ShareDialog.qml
    src/ui/components/ShortcutKeyBadge.qml
    src/ui/components/SidebarNavButton.qml
    src/ui/components/SkeletonBlock.qml
    src/ui/components/SmoothWheelHandler.qml
    src/ui/components/SpotlightCatalogsDialog.qml
    src/ui/components/SpotlightHero.qml
    src/ui/components/TaxonomySection.qml
    src/ui/components/TopBar.qml
    src/ui/components/WindowResizeHandles.qml
    src/ui/pages/AddonsPage.qml
    src/ui/pages/AuthPage.qml
    src/ui/pages/BoardPage.qml
    src/ui/pages/CalendarPage.qml
    src/ui/pages/DetailsPage.qml
    src/ui/pages/DiscoverPage.qml
    src/ui/pages/DownloadsPage.qml
    src/ui/pages/LibraryPage.qml
    src/ui/pages/PlaceholderTabPage.qml
    src/ui/pages/PlayerPage.qml
    src/ui/pages/SearchPage.qml
    src/ui/pages/SettingsPage.qml
    src/ui/pages/StartupSplashPage.qml
)

set_source_files_properties(src/ui/theme/Theme.qml PROPERTIES
    QT_QML_SINGLETON_TYPE TRUE
    QT_RESOURCE_ALIAS Theme.qml
)

set_source_files_properties(src/ui/a11y/A11y.qml PROPERTIES
    QT_QML_SINGLETON_TYPE TRUE
    QT_RESOURCE_ALIAS A11y.qml
)

if(STREMIO_ENABLE_QMLTC)
    # Main.qml uses LayoutMirroring attached properties; qmltc-generated
    # code references QQuickLayoutMirroringAttached, whose symbols are
    # not exported by any Qt 6.12.1 shared library, so the generated
    # root type cannot link yet. Skip qmltc for the root file only; it
    # stays on qmlcachegen and main.cpp keeps instantiating it via
    # QQmlComponent. Revisit when Qt exports the private symbol.
    set_source_files_properties(src/ui/Main.qml PROPERTIES
        QT_QML_SKIP_TYPE_COMPILER TRUE
    )
endif()

foreach(_qml_file IN LISTS STREMIO_QML_FILES)
    if(NOT _qml_file STREQUAL "src/ui/theme/Theme.qml" AND NOT _qml_file STREQUAL "src/ui/a11y/A11y.qml")
        get_filename_component(_qml_name "${_qml_file}" NAME)
        set_source_files_properties("${_qml_file}" PROPERTIES
            QT_RESOURCE_ALIAS "${_qml_name}"
        )
    endif()
endforeach()

file(GLOB STREMIO_ICON_ASSETS RELATIVE "${CMAKE_CURRENT_SOURCE_DIR}" CONFIGURE_DEPENDS "assets/icons/*.svg")
file(GLOB STREMIO_IMAGE_ASSETS RELATIVE "${CMAKE_CURRENT_SOURCE_DIR}" CONFIGURE_DEPENDS "assets/images/*")
file(GLOB STREMIO_FONT_ASSETS RELATIVE "${CMAKE_CURRENT_SOURCE_DIR}" CONFIGURE_DEPENDS "assets/fonts/*")

# Run qmlcontextpropertydump before qmllint so context-property usage
# warns distinctly from unqualified access (new in Qt 6.11; must be set
# before the first qt_add_qml_module call).
set(QT_QMLLINT_CONTEXT_PROPERTY_DUMP ON)

qt_add_library(stremio_qt_ui STATIC)
set(_stremio_qmltc_arg "")
if(STREMIO_ENABLE_QMLTC)
    set(_stremio_qmltc_arg ENABLE_TYPE_COMPILER)
endif()
set(_stremio_video_backend_sources
    src/VideoRenderBackend.h
    src/MpvPlayerController.cpp
    src/MpvPlayerController.h
)
if(STREMIO_ENABLE_LIBMPV_D3D11)
    list(APPEND _stremio_video_backend_sources
        src/MpvD3D11RenderBackend.cpp
        src/MpvD3D11RenderBackend.h
    )
elseif(STREMIO_ENABLE_LIBMPV_GL)
    list(APPEND _stremio_video_backend_sources
        src/MpvGlRenderBackend.cpp
        src/MpvGlRenderBackend.h
    )
else()
    list(APPEND _stremio_video_backend_sources
        src/VideoRenderBackendStub.cpp
    )
endif()

qt_add_qml_module(stremio_qt_ui
    URI Stremio
    VERSION 1.0
    ${_stremio_qmltc_arg}
    RESOURCE_PREFIX /qt/qml
    OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/Stremio"
    NO_GENERATE_EXTRA_QMLDIRS
    IMPORTS
        QtQuick
        QtQuick.Layouts
        QtQuick.Templates
    SOURCES
        ${_stremio_video_backend_sources}
        src/AddonListModel.cpp
        src/AddonListModel.h
        src/AddonsController.cpp
        src/AddonsController.h
        src/AuthController.cpp
        src/AuthController.h
        src/BoardController.cpp
        src/BoardController.h
        src/BoardCatalogListModel.cpp
        src/BoardCatalogListModel.h
        src/BoardSectionModel.cpp
        src/BoardSectionModel.h
        src/BridgeCallbacks.h
        src/BridgeClient.cpp
        src/BridgeClient.h
        src/BridgeTypes.h
        src/CalendarCellListModel.cpp
        src/CalendarCellListModel.h
        src/CalendarController.cpp
        src/CalendarController.h
        src/CalendarItemListModel.cpp
        src/CalendarItemListModel.h
        src/ContentSettingsController.cpp
        src/ContentSettingsController.h
        src/ContentSettingsModel.cpp
        src/ContentSettingsModel.h
        src/ControllerUtils.h
        src/DetailsController.cpp
        src/DetailsController.h
        src/DiscoverController.cpp
        src/DiscoverController.h
        src/DiscoverFilterModel.cpp
        src/DiscoverFilterModel.h
        src/DownloadsController.cpp
        src/DownloadsController.h
        src/DownloadTitleListModel.cpp
        src/DownloadTitleListModel.h
        src/EpisodeListModel.cpp
        src/EpisodeListModel.h
        src/LibraryController.cpp
        src/LibraryController.h
        src/MediaCardListModel.cpp
        src/MediaCardListModel.h
        src/ModelUtils.h
        src/NavigationState.cpp
        src/NavigationState.h
        src/ProfileListModel.cpp
        src/ProfileListModel.h
        src/ProfilePickerController.cpp
        src/ProfilePickerController.h
        src/SearchController.cpp
        src/SearchController.h
        src/SearchDownloadListModel.cpp
        src/SearchDownloadListModel.h
        src/SettingsController.cpp
        src/SettingsController.h
        src/SpotlightListModel.cpp
        src/SpotlightListModel.h
        src/SearchSuggestionModel.cpp
        src/SearchSuggestionModel.h
        src/StreamListModel.cpp
        src/StreamListModel.h
        src/StremioIconProvider.cpp
        src/StremioIconProvider.h
        src/StremioImageProvider.cpp
        src/StremioImageProvider.h
        src/ThemeHelper.cpp
        src/ThemeHelper.h
        src/WindowFocusFilter.cpp
        src/WindowFocusFilter.h
    QML_FILES
        ${STREMIO_QML_FILES}
    RESOURCES
        ${STREMIO_ICON_ASSETS}
        ${STREMIO_IMAGE_ASSETS}
        ${STREMIO_FONT_ASSETS}
)

qt_add_shaders(stremio_qt_ui "stremio_shaders"
    PREFIX "/qt/qml/Stremio/shaders"
    BASE
        src/ui/shaders
    FILES
        src/ui/shaders/rounded_image.frag
)

# qmlcachegen- and qmltc-generated TUs are compiled as part of
# stremio_qt_ui itself (Qt adds them to the backing target as
# ${BINARY_DIR}/.rcc/qmlcache/*.cpp and ${BINARY_DIR}/.qmltc/<target>/*.cpp;
# there is no separate generated-code target to retarget). Keep -Werror
# for first-party sources, but demote diagnostics on the generated ones
# so Release (-O3) false positives such as -Wnull-dereference cannot fail
# the build. Mirrors the qt_bridge_cxx exemption above. The source
# COMPILE_WARNING_AS_ERROR property does not remove the flag here
# (compile_commands still shows -Werror on generated files), so demote
# via COMPILE_OPTIONS instead: -Wno-error for GCC/Clang, /WX- for MSVC.
get_target_property(_stremio_ui_sources stremio_qt_ui SOURCES)
set(_stremio_qmlcache_sources "")
foreach(_stremio_source IN LISTS _stremio_ui_sources)
    if(_stremio_source MATCHES "/\\.(rcc/qmlcache|qmltc/[^/]+)/[^/]+\\.cpp$")
        list(APPEND _stremio_qmlcache_sources "${_stremio_source}")
    endif()
endforeach()
if(_stremio_qmlcache_sources)
    if(MSVC)
        set_source_files_properties(${_stremio_qmlcache_sources} PROPERTIES
            COMPILE_OPTIONS "/WX-"
        )
    elseif(CMAKE_CXX_COMPILER_ID STREQUAL "GNU" OR CMAKE_CXX_COMPILER_ID MATCHES "Clang")
        set_source_files_properties(${_stremio_qmlcache_sources} PROPERTIES
            COMPILE_OPTIONS "-Wno-error"
        )
    endif()
endif()
unset(_stremio_ui_sources)
unset(_stremio_qmlcache_sources)
unset(_stremio_source)

target_include_directories(stremio_qt_ui
    PUBLIC
        ${CMAKE_CURRENT_SOURCE_DIR}/src
)

target_link_libraries(stremio_qt_ui
    PUBLIC
        Qt6::Gui
        Qt6::Qml
        Qt6::Quick
        Qt6::QuickLayouts
        Qt6::QuickTemplates2
        Qt6::Svg
        qt_bridge_cxx
        qt_bridge
        ${STREMIO_RUST_NATIVE_LIBS}
    PRIVATE
        # Empty unless STREMIO_ENABLE_QMLTC; the qmltc-generated sources
        # in this target need the private headers at compile time.
        ${_stremio_qmltc_libs}
        stremio::compiler_flags
)

qt_add_executable(stremio-qt
    src/main.cpp
)

target_compile_definitions(stremio-qt
    PRIVATE
        STREMIO_QT_VERSION="${PROJECT_VERSION}"
)

if(STREMIO_ENABLE_QML_DEBUG)
    target_compile_definitions(stremio_qt_ui PUBLIC QT_QML_DEBUG)
    target_compile_definitions(stremio-qt PRIVATE QT_QML_DEBUG)
endif()

if(_stremio_has_libmpv)
    target_compile_definitions(stremio_qt_ui PUBLIC STREMIO_HAS_LIBMPV=1)
    target_link_libraries(stremio_qt_ui PRIVATE Qt6::GuiPrivate)
else()
    target_compile_definitions(stremio_qt_ui PUBLIC STREMIO_HAS_LIBMPV=0)
endif()

if(STREMIO_ENABLE_LIBMPV_GL)
    target_compile_definitions(stremio_qt_ui PUBLIC STREMIO_HAS_LIBMPV_GL=1)
else()
    target_compile_definitions(stremio_qt_ui PUBLIC STREMIO_HAS_LIBMPV_GL=0)
endif()

if(STREMIO_ENABLE_LIBMPV_D3D11)
    target_compile_definitions(stremio_qt_ui PUBLIC STREMIO_HAS_LIBMPV_D3D11=1)
    if(WIN32)
        target_include_directories(stremio_qt_ui PRIVATE "${STREMIO_MPV_INCLUDE_DIR}")
    endif()
else()
    target_compile_definitions(stremio_qt_ui PUBLIC STREMIO_HAS_LIBMPV_D3D11=0)
endif()

if(UNIX AND NOT APPLE AND Qt6GuiPrivate_FOUND AND Qt6WaylandClientPrivate_FOUND)
    target_compile_definitions(stremio_qt_ui PRIVATE STREMIO_HAS_WAYLAND_WINDOW_MENU=1)
    target_link_libraries(stremio_qt_ui PRIVATE Qt6::GuiPrivate Qt6::WaylandClientPrivate)
endif()

if(UNIX AND NOT APPLE AND Qt6DBus_FOUND)
    target_compile_definitions(stremio_qt_ui PUBLIC STREMIO_HAS_DBUS=1)
    target_link_libraries(stremio_qt_ui PRIVATE Qt6::DBus)
else()
    target_compile_definitions(stremio_qt_ui PUBLIC STREMIO_HAS_DBUS=0)
endif()

target_link_libraries(stremio-qt
    PRIVATE
        stremio_qt_ui
        stremio_qt_uiplugin
        stremio::compiler_flags
)

if(WIN32 AND STREMIO_ENABLE_LIBMPV_D3D11)
    add_custom_command(TARGET stremio-qt POST_BUILD
        COMMAND ${CMAKE_COMMAND} -E copy_if_different
            "${STREMIO_MPV_DLL}"
            "$<TARGET_FILE_DIR:stremio-qt>/libmpv-2.dll"
        COMMENT "Copying libmpv-2.dll next to stremio-qt.exe"
    )
endif()

# Formatting targets (clang-format & qmlformat)
find_program(CLANG_FORMAT_BIN
    NAMES clang-format clang-format-22 clang-format-21 clang-format-20 clang-format-19 clang-format-18 clang-format-17
)

find_program(QMLFORMAT_BIN
    NAMES qmlformat qmlformat-qt6
    HINTS
        ${QT6_INSTALL_BINS}
        ${_qt6_install_prefix}/bin
)

if(CLANG_FORMAT_BIN)
    file(GLOB_RECURSE ALL_CXX_SOURCE_FILES
        ${CMAKE_CURRENT_SOURCE_DIR}/src/*.cpp
        ${CMAKE_CURRENT_SOURCE_DIR}/src/*.h
        ${CMAKE_CURRENT_SOURCE_DIR}/tests/*.cpp
    )
    add_custom_target(format-cpp
        COMMAND ${CLANG_FORMAT_BIN} -i -style=file ${ALL_CXX_SOURCE_FILES}
        COMMENT "Formatting C++ source files with clang-format"
    )
    add_custom_target(format-check-cpp
        COMMAND ${CLANG_FORMAT_BIN} --dry-run --Werror -style=file ${ALL_CXX_SOURCE_FILES}
        COMMENT "Checking C++ source file formatting with clang-format"
    )
endif()

if(QMLFORMAT_BIN)
    file(GLOB_RECURSE ALL_QML_SOURCE_FILES
        ${CMAKE_CURRENT_SOURCE_DIR}/src/ui/*.qml
    )
    add_custom_target(format-qml
        COMMAND ${QMLFORMAT_BIN} --inplace ${ALL_QML_SOURCE_FILES}
        COMMENT "Formatting QML source files with qmlformat"
    )
endif()

if(TARGET format-cpp AND TARGET format-qml)
    add_custom_target(format
        DEPENDS format-cpp format-qml
        COMMENT "Formatting all C++ and QML files"
    )
elseif(TARGET format-cpp)
    add_custom_target(format DEPENDS format-cpp)
elseif(TARGET format-qml)
    add_custom_target(format DEPENDS format-qml)
endif()

add_custom_target(check-aot
    COMMAND bash "${CMAKE_CURRENT_SOURCE_DIR}/scripts/check-aot-stats.sh" "${CMAKE_BINARY_DIR}"
    DEPENDS all_aotstats
    COMMENT "Validating QML AOT compilation statistics"
)

# qt_add_qml_module creates all_qmllint (per-module lint with the
# generated import paths, resources, and the .qmllint.ini severities);
# a hand-rolled qmllint invocation would miss the C++ type info, so
# there is deliberately no fallback. Expose it as check-qml next to
# check-aot. Not part of the default build.
if(NOT TARGET check-qml AND TARGET all_qmllint)
    add_custom_target(check-qml
        DEPENDS all_qmllint
        COMMENT "Linting QML files with qmllint"
    )
endif()

include(CTest)
enable_testing()

if(BUILD_TESTING)
    find_package(Qt6 6.12 REQUIRED COMPONENTS Test)

    qt_add_executable(test_bridge
        tests/test_bridge.cpp
    )
    target_link_libraries(test_bridge
        PRIVATE
            stremio_qt_ui
            stremio_qt_uiplugin
            stremio::compiler_flags
            Qt6::Test
    )
    set_target_properties(test_bridge PROPERTIES
        CXX_CLANG_TIDY ""
        C_CLANG_TIDY ""
    )

    if(WIN32 AND STREMIO_ENABLE_LIBMPV_D3D11)
        target_include_directories(test_bridge PRIVATE "${STREMIO_MPV_INCLUDE_DIR}")
        add_custom_command(TARGET test_bridge POST_BUILD
            COMMAND ${CMAKE_COMMAND} -E copy_if_different
                "${STREMIO_MPV_DLL}"
                "$<TARGET_FILE_DIR:test_bridge>/libmpv-2.dll"
            COMMENT "Copying libmpv-2.dll next to test_bridge.exe"
        )
    endif()

    add_test(NAME BridgeSmokeTest COMMAND test_bridge)
    set_tests_properties(BridgeSmokeTest PROPERTIES
        ENVIRONMENT "QT_QPA_PLATFORM=offscreen;STREMIO_CREDENTIAL_STORE=memory"
        TIMEOUT 60
        RESOURCE_LOCK bridge_session
    )

    # Own process: boots a real session twice in one process and probes
    # garbage controller inputs against the live Rust side. A panic across
    # the FFI boundary (panic=abort in release) must fail only this entry.
    add_test(NAME BridgeRestartTest
        COMMAND test_bridge sessionRestartAndGarbageInputsSurvive)
    set_tests_properties(BridgeRestartTest PROPERTIES
        ENVIRONMENT "QT_QPA_PLATFORM=offscreen;STREMIO_CREDENTIAL_STORE=memory"
        TIMEOUT 120
        RESOURCE_LOCK bridge_session
    )

    if(UNIX AND NOT APPLE)
        add_test(NAME NoQtCopyRelocTest
            COMMAND bash "${CMAKE_CURRENT_SOURCE_DIR}/scripts/check-no-qt-copy-reloc.sh" "$<TARGET_FILE:stremio-qt>"
        )
    endif()
endif()

if(ENABLE_LTO)
    include(CheckIPOSupported)
    # check_ipo_supported() probes using CMAKE_<LANG>_FLAGS rather than target
    # link options, so include the selected fast linker in the probe.
    set(_stremio_saved_cxx_flags "${CMAKE_CXX_FLAGS}")
    set(_stremio_saved_c_flags "${CMAKE_C_FLAGS}")
    if(NOT STREMIO_FAST_LINKER_FLAG STREQUAL "")
        string(APPEND CMAKE_CXX_FLAGS " ${STREMIO_FAST_LINKER_FLAG}")
        string(APPEND CMAKE_C_FLAGS " ${STREMIO_FAST_LINKER_FLAG}")
    endif()
    check_ipo_supported(RESULT ipo_supported OUTPUT ipo_error)
    set(CMAKE_CXX_FLAGS "${_stremio_saved_cxx_flags}")
    set(CMAKE_C_FLAGS "${_stremio_saved_c_flags}")
    if(ipo_supported)
        # Apply to every C++ target that produces or links code: the static UI
        # library holds most of the application, the plugin/init targets are
        # archived into the executable, and the test links the LTO archive.
        foreach(_stremio_lto_target IN ITEMS
            stremio-qt
            stremio_qt_ui
            stremio_qt_uiplugin
            stremio_qt_uiplugin_init
            qt_bridge_cxx
            test_bridge
        )
            if(TARGET ${_stremio_lto_target})
                set_target_properties(${_stremio_lto_target} PROPERTIES
                    INTERPROCEDURAL_OPTIMIZATION_RELEASE TRUE
                )
            endif()
        endforeach()
    else()
        message(WARNING "LTO requested but unavailable: ${ipo_error}")
    endif()
endif()
