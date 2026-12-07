Name:           oscreen
Version:        0.1.0
Release:        0.1.dev
Summary:        Virtual and primary display controller for Sway
License:        MIT
URL:            https://github.com/H234598/OScreen
Source0:        oscreen
Source1:        oscreen.conf
Source2:        LICENSE
BuildArch:      x86_64
Requires:       sway >= 1.10.1

# This package ships a CI-built binary without changing it. The RPM dependency
# generator still inspects the final executable and records its ELF requirements.
%global debug_package %{nil}
%global _build_id_links none
%global __os_install_post %{nil}

%description
Keeps a virtual 1920x1080 display available and selects the active primary
display when present. Includes an opt-in Sway session startup snippet.

%install
install -Dm755 "%{SOURCE0}" "%{buildroot}%{_bindir}/oscreen"
install -Dm644 "%{SOURCE1}" "%{buildroot}%{_datadir}/oscreen/sway.conf"
install -Dm644 "%{SOURCE2}" "%{buildroot}%{_licensedir}/oscreen/copyright"

%files
%{_bindir}/oscreen
%dir %{_datadir}/oscreen
%{_datadir}/oscreen/sway.conf
%dir %{_licensedir}/oscreen
%license %{_licensedir}/oscreen/copyright
