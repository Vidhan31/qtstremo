Name:           stremio-qt
Version:        %{app_version}
Release:        %{?app_release}%{!?app_release:1}%{?dist}
Summary:        Native Qt desktop client for Stremio

License:        GPL-3.0-only
URL:            https://github.com/Vidhan31/qtstremo

# Built from the pre-staged release binary in CI (system Qt 6.12, no bundled
# low-level system libraries).
%global debug_package %{nil}
%global __brp_check_rpaths %{nil}
%if 0%{?_has_private_mpv}
%global __provides_exclude_from ^%{_libdir}/%{name}/.*$
%global __requires_exclude ^lib(mpv|placebo)\\.so.*$
%endif

Requires:       hicolor-icon-theme
Requires:       qt6-qtbase >= 6.12
Requires:       qt6-qtdeclarative >= 6.12
Requires:       qt6-qtsvg >= 6.12
Requires:       qt6-qtimageformats >= 6.12
Requires:       qt6-qtwayland >= 6.12

%description
A native desktop client for Stremio built with Qt 6, Rust, and embedded
libmpv playback. Uses system Qt 6.12 and system libraries.

%install
rm -rf %{buildroot}
mkdir -p %{buildroot}%{_bindir}
mkdir -p %{buildroot}%{_datadir}/applications
mkdir -p %{buildroot}%{_datadir}/metainfo
mkdir -p %{buildroot}%{_datadir}/icons/hicolor/scalable/apps

install -m 0755 %{_sourcedir}/stremio-qt %{buildroot}%{_bindir}/stremio-qt
if [ -d "%{_sourcedir}/lib" ] && [ -n "$(ls -A "%{_sourcedir}/lib")" ]; then
    mkdir -p %{buildroot}%{_libdir}/%{name}
    cp -a %{_sourcedir}/lib/* %{buildroot}%{_libdir}/%{name}/
fi
install -m 0644 %{_sourcedir}/com.stremio.StremioNative.desktop %{buildroot}%{_datadir}/applications/com.stremio.StremioNative.desktop
install -m 0644 %{_sourcedir}/com.stremio.StremioNative.metainfo.xml %{buildroot}%{_datadir}/metainfo/com.stremio.StremioNative.metainfo.xml
install -m 0644 %{_sourcedir}/com.stremio.StremioNative.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/com.stremio.StremioNative.svg
mkdir -p %{buildroot}%{_licensedir}/%{name}
install -m 0644 %{_sourcedir}/LICENSE %{buildroot}%{_licensedir}/%{name}/LICENSE

%files
%license %{_licensedir}/%{name}/LICENSE
%{_bindir}/stremio-qt
%if 0%{?_has_private_mpv}
%{_libdir}/%{name}
%endif
%{_datadir}/applications/com.stremio.StremioNative.desktop
%{_datadir}/metainfo/com.stremio.StremioNative.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/com.stremio.StremioNative.svg
