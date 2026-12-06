# OScreen (Only-Screen)

OScreen is a work-in-progress fork of UScreen. It is intended to make Android devices usable as the only display of a desktop computer or as copies of its primary physical display.

## Intended behavior

- Start a virtual desktop output during graphical startup, before any Android device is connected. Keep that output for the lifetime of the graphical session.
- If a physical display is active, send the primary display to all connected devices. Otherwise, send the virtual display.
- Automatically attach USB-connected Android devices that have authorized this computer for USB debugging. Connecting or disconnecting one device must not change the host's display topology or interrupt the other devices.
- Use a 1920 × 1080 stream and 150% scaling by default. Fit the full image on each Android device without stretching or changing its system-wide display settings.
- Support Fedora, Debian, Nobara and FreeBSD. Platform support will be listed as verified only after the actual display and USB path have been tested.

## Source and status

This repository starts at commit [`8fcfe9e`](https://github.com/H234598/UScreen/commit/8fcfe9e83e98b33e61c7d40275a7b1686e3272da) from [H234598/UScreen](https://github.com/H234598/UScreen). It retains UScreen's Git history and MIT license. To compare against that fork from a fresh clone, run:

```sh
git remote add uscreen https://github.com/H234598/UScreen.git
git fetch uscreen main
git log uscreen/main..main
```

The current code is the UScreen baseline. It does not yet implement the behavior above. The inherited build and install instructions are for [UScreen](USCREEN.md). There is no OScreen release yet.
