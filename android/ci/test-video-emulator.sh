#!/usr/bin/env bash
set -euo pipefail

image='system-images;android-30;google_apis;x86_64'
serial=emulator-5554
log="${RUNNER_TEMP:?}/oscreen-emulator.log"
tools_bin="${ANDROID_HOME:?}/cmdline-tools/latest/bin"
if [[ ! -x $tools_bin/sdkmanager ]]; then
  sdkmanager_path=$(find "$ANDROID_HOME/cmdline-tools" -path '*/bin/sdkmanager' -type f | sort -V | tail -n 1)
  tools_bin=$(dirname "${sdkmanager_path:?Android command line tools not found}")
fi
"$tools_bin/sdkmanager" emulator "$image"
"$tools_bin/avdmanager" create avd --name oscreen-video --package "$image" <<<no
sudo chown "$(id -u)" /dev/kvm
"$ANDROID_HOME/emulator/emulator" -avd oscreen-video -port 5554 -no-window \
  -no-audio -no-snapshot -no-boot-anim -gpu software >"$log" 2>&1 &
emu_pid=$!

cleanup() {
  if (( $? != 0 )); then
    timeout 10 adb -s "$serial" logcat -d -s UScreenVideo MediaCodec CCodec AndroidRuntime || true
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
  if [[ $(timeout 5 adb -s "$serial" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r') == 1 ]]; then
    booted=true
    break
  fi
  sleep 2
done
"$booted"
adb -s "$serial" install app/build/outputs/apk/debug/app-debug.apk
adb -s "$serial" install app/build/outputs/apk/androidTest/debug/app-debug-androidTest.apk
result=$(timeout 60 adb -s "$serial" shell am instrument -w \
  org.telacore.oscreen.test/com.uscreen.OScreenVideoProbe)
printf '%s\n' "$result"
grep -Fxq 'INSTRUMENTATION_RESULT: stream=OSCREEN_RENDER_PASS red-blue-red 1920x1080' <<<"$result"
grep -Fxq 'INSTRUMENTATION_CODE: -1' <<<"$result"
