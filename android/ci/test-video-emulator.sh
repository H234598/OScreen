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
    timeout 10 "${adb[@]}" logcat -d -s UScreenVideo MediaCodec CCodec AndroidRuntime || true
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
# Change only the disposable emulator's display. MainActivity rotates to
# landscape, and the probe verifies dimensions in the actual app window.
"${adb[@]}" shell wm density 160
"${adb[@]}" shell wm size 900x1200
"${adb[@]}" shell wm size
run_probe 'viewport=OSCREEN_VIEWPORT_PASS tablet window=1200x900 surface=1200x675 centered' -e viewport tablet
"${adb[@]}" shell wm size 720x1600
"${adb[@]}" shell wm size
run_probe 'viewport=OSCREEN_VIEWPORT_PASS wide window=1600x720 surface=1280x720 centered' -e viewport wide
