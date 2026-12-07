These four packet segments were recorded by `oscreen --capture-android` at
commit `df5357b` in a Debian 13 test VM with two emulated DRM connectors.
They contain synthetic Sway test scenes, not user desktop or device data.
Each segment contains the original four-byte-length-prefixed codec
configuration, a H.264 keyframe, and any subsequent frame in that phase.
The segments retain frame sequence numbers 0 through 5. Concatenating them in
test order recreates the recording with SHA-256
`d68496906914552dd514b205fcdd56ef650d08ad79c1870074376b1816da4ffe`.

| Asset | Scene |
| --- | --- |
| `green-primary.packets` | Preferred `Virtual-2`, green with black side bars |
| `red-fallback.packets` | Fallback `Virtual-1`, red with black side bars |
| `blue-virtual.packets` | OScreen-owned `HEADLESS-2`, blue, filling the 1920×1080 stream |
| `green-return.packets` | Preferred `Virtual-2` after it was re-enabled, green with black side bars |

The probe serves them in order on one emulator-local connection. It checks
actual center chroma and edge luminance at the decoder surface. It does not
exercise USB attachment, Android authorization, or app UI startup.
