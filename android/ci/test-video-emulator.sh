#!/usr/bin/env bash
set -euo pipefail

image='system-images;android-30;google_apis;x86_64'
serial=emulator-5554
log="${RUNNER_TEMP:?}/oscreen-emulator.log"
tools_bin="${ANDROID_HOME:?}/cmdline-tools/latest/bin"
adb=("$ANDROID_HOME/platform-tools/adb" -s "$serial")
export ANDROID_AVD_HOME="$RUNNER_TEMP/oscreen-avd"
mkdir -p "$ANDROID_AVD_HOME"
test -x "${adb[0]}"
if [[ ! -x $tools_bin/sdkmanager ]]; then
  sdkmanager_path=$(find "$ANDROID_HOME/cmdline-tools" -path '*/bin/sdkmanager' -type f | sort -V | tail -n 1)
  tools_bin=$(dirname "${sdkmanager_path:?Android command line tools not found}")
fi
"$tools_bin/sdkmanager" emulator "$image"
# Android 11 caps forced sizes at twice the initial display dimensions.
"$tools_bin/avdmanager" create avd --name oscreen-video --package "$image" --device pixel_2 \
  --path "$ANDROID_AVD_HOME/oscreen-video.avd" <<<no
test -s "$ANDROID_AVD_HOME/oscreen-video.ini"
sudo chown "$(id -u)" /dev/kvm
"$ANDROID_HOME/emulator/emulator" -avd oscreen-video -port 5554 -no-window \
  -no-audio -no-snapshot -no-boot-anim -gpu software >"$log" 2>&1 &
emu_pid=$!

cleanup() {
  if (( $? != 0 )); then
    timeout 10 "${adb[@]}" logcat -d -s OScreenWindowProbe UScreenVideo MediaCodec CCodec AndroidRuntime || true
    tail -n 100 "$log"
  fi
  kill "$emu_pid" 2>/dev/null || true
  wait "$emu_pid" 2>/dev/null || true
}
trap cleanup EXIT

deadline=$((SECONDS + 240))
booted=false
while (( SECONDS < deadline )); do
  kill -0 "$emu_pid"
  if [[ $(timeout 5 "${adb[@]}" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r') == 1 ]]; then
    booted=true
    break
  fi
  sleep 2
done
"$booted"
"${adb[@]}" install app/build/outputs/apk/debug/app-debug.apk
"${adb[@]}" install app/build/outputs/apk/androidTest/debug/app-debug-androidTest.apk
run_probe() {
  local expected=$1 result
  shift
  result=$(timeout 60 "${adb[@]}" shell am instrument -w -r "$@" \
    org.telacore.oscreen.test/com.uscreen.OScreenVideoProbe)
  result=${result//$'\r'/}
  printf '%s\n' "$result"
  grep -Fxq "INSTRUMENTATION_RESULT: $expected" <<<"$result"
  grep -Fxq 'INSTRUMENTATION_CODE: -1' <<<"$result"
}

run_probe 'stream=OSCREEN_RENDER_PASS green-red-blue-green 1920x1080'
# Pin the disposable display so sensor orientation cannot transpose the profiles.
# This Android shell returns nonzero even when it prints help successfully.
wm_help=$("${adb[@]}" shell wm help 2>&1 || true)
case "$wm_help" in
  *fixed-to-user-rotation*) rotation_command=fixed-to-user-rotation ;;
  *set-fix-to-user-rotation*) rotation_command=set-fix-to-user-rotation ;;
  *) printf 'No fixed-rotation command in Android wm help:\n%s\n' "$wm_help" >&2; exit 1 ;;
esac
"${adb[@]}" shell settings put system accelerometer_rotation 0
"${adb[@]}" shell settings put system user_rotation 0
"${adb[@]}" shell wm "$rotation_command" enabled
"${adb[@]}" shell wm density 160
"${adb[@]}" shell wm size 1200x900
"${adb[@]}" shell wm size
run_probe 'viewport=OSCREEN_VIEWPORT_PASS tablet window=1200x900 surface=1200x675 centered' -e viewport tablet
"${adb[@]}" shell wm size 1600x720
"${adb[@]}" shell wm size
run_probe 'viewport=OSCREEN_VIEWPORT_PASS wide window=1600x720 surface=1280x720 centered' -e viewport wide
"${adb[@]}" shell wm size 1200x900
run_probe 'window_render=OSCREEN_WINDOW_RENDER_PASS green-red-blue-green window=1200x900 surface=1200x675' -e viewport rendered
