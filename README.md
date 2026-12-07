# OScreen (Only-Screen)

OScreen is a work-in-progress fork of UScreen. It is intended to make Android devices usable as the only display of a desktop computer or as copies of its primary physical display.

## Intended behavior

- Start a virtual desktop output during graphical startup, before any Android device is connected. Keep that output for the lifetime of the graphical session.
- If a physical display is active, send the primary display to all connected devices. Otherwise, send the virtual display.
- Automatically attach USB-connected Android devices that have authorized this computer for USB debugging. Connecting or disconnecting one device must not change the host's display topology or interrupt the other devices.
- Use a 1920 × 1080 stream and 150% scaling by default. Fit the full image on each Android device without stretching or changing its system-wide display settings.
- Support Fedora, Debian, Nobara, AlmaLinux, and FreeBSD. Platform support will be listed as verified only after the actual display and USB path have been tested.

## Source and status

This repository starts at commit [`8fcfe9e`](https://github.com/H234598/UScreen/commit/8fcfe9e83e98b33e61c7d40275a7b1686e3272da) from [H234598/UScreen](https://github.com/H234598/UScreen). It retains UScreen's Git history and MIT license. To compare against that fork from a fresh clone, run:

```sh
git remote add uscreen https://github.com/H234598/UScreen.git
git fetch uscreen main
git log uscreen/main..main
```

## Sway display controller

Build the host controller with `cargo build --locked --release -p uscreen --bin oscreen`. Put `target/release/oscreen` on your Sway session's `PATH` and include [the Sway startup snippet](packaging/sway/oscreen.conf) once in your main Sway configuration. It runs after the compositor is available. You do not need an Android device to start the virtual output.

The controller keeps one virtual output at 1920 × 1080 and 150% scaling. It reports source changes as newline-delimited JSON. It selects the active physical display when one is available and the virtual display otherwise. Sway doesn't designate a primary display, so by default OScreen chooses the active physical connector whose name sorts first. To prefer a specific connector, change the startup command to, for example, `exec oscreen --primary eDP-1`. OScreen does not change the physical outputs.

Development tests have exercised Sway startup, reuse of the virtual output after an OScreen restart, and local 1080p H.264 capture on Fedora 45, Debian 13, Nobara 44 (live system), AlmaLinux 10.3, and FreeBSD 14.4 (amd64). Source switching was tested with an emulated DRM output on Debian. These results do not cover other desktop environments, physical cable hotplug, or USB streaming.

### Linux development packages

Download `oscreen-linux-packages` from a successful **OScreen display** run in GitHub Actions. This artifact contains an amd64 `.deb` and an x86-64 `.rpm`. On Debian 13 use `sudo apt install ./oscreen_*_amd64.deb`. On Fedora, Nobara, or AlmaLinux 10 use `sudo dnf install ./oscreen-*.x86_64.rpm`. The packages need Sway 1.10.1 or later from your distribution or an already configured repository. Capture tools are optional and can be installed separately as described below.

Add `include /usr/share/oscreen/sway.conf` once to your Sway configuration and start a fresh Sway session. Use this include in place of any existing `exec oscreen` entry, so the session starts only one controller. The package does not modify user settings, install a service, or load a kernel module. To remove it, delete the include and remove the `oscreen` package with `apt` or `dnf`. Old sessions keep their virtual output until they end.

### FreeBSD development package

On FreeBSD 14.4 amd64, use the `oscreen` binary from the **OScreen display** run's `oscreen-freebsd-amd64-display` artifact. From a checkout at the same commit, package that binary using the native `pkg` tool. These commands do not need root privileges.

```sh
mkdir -p dist-freebsd
sh packaging/oscreen/test-freebsd.sh /path/to/oscreen dist-freebsd
```

With Sway already installed, run `pkg add dist-freebsd/oscreen-0.1.0.a0.pkg` as root. Add `include /usr/local/share/oscreen/sway.conf` once to your Sway configuration and start a fresh session. The package does not enable any service or edit session settings. To remove OScreen, delete the include and run `pkg delete oscreen` as root.

## Local video capture

With `wf-recorder` and an FFmpeg build that includes the `libx264` encoder, run `oscreen --capture > screen.h264` inside Sway instead of starting the display-only controller. Only one OScreen controller runs per Sway session. The video is an Annex B H.264 stream at 1920 × 1080. The image is fitted into the frame without stretching, and source changes begin with fresh decoder headers and a keyframe. Status messages and recorder diagnostics go to stderr. No microphone or system audio is captured.

For offline testing, `oscreen --capture-android > screen.packets` writes the same picture using the Android video packet format, including a separate decoder configuration before the first frame and after a source change. This mode does not start a listener, call ADB, or connect to a device.

The display controller and local video capture are working parts of OScreen. The inherited build and installation instructions are for [UScreen](USCREEN.md). There is no OScreen release yet.

## Android development build

From `android/`, run `bash ./gradlew -Poscreen=true :app:assembleDebug` to build the separate `org.telacore.oscreen` app. Without `-Poscreen=true`, the build still targets `com.uscreen`. The OScreen app fits the full 1920 × 1080 canvas into the available screen space and centers it without changing Android's display settings. Automatic USB attachment and host-to-app transport are not implemented yet, so the APK alone is not a usable external monitor.
