These three packet segments were recorded by `oscreen --capture-android` at
commit `45e886f` in a Debian 13 test VM. They contain synthetic red and blue Sway
test scenes, not desktop or device data. Each segment contains the original
four-byte-length-prefixed codec configuration and one H.264 keyframe. The
segments retain frame sequence numbers 0, 1, and 2, respectively.

| Asset | Scene |
| --- | --- |
| `red-physical.packets` | Red primary output fitted inside the 1920×1080 stream with black pillars |
| `blue-virtual.packets` | Blue headless output filling the 1920×1080 stream |
| `red-return.packets` | Red primary output after reconnect |

The probe serves them in order on one emulator-local connection. It checks
actual center chroma and edge luminance at the decoder surface. It does not
exercise USB attachment, Android authorization, or app UI startup.
