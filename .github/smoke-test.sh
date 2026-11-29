#!/usr/bin/env bash
# Start the Linux desktop app exactly as users get it and require it to load.
#
#   .github/smoke-test.sh path/to/modifile-gui
#
# With MODIFILE_SMOKE_TEST set, the app's page calls back once it has drawn
# and received the game list from the backend, and the app exits 0. So a pass
# means the AppImage mounted, every bundled library loaded, the webview
# rendered, the page's script ran and the backend answered. Anything short of
# that — a crash, a missing library, a window that never finishes loading —
# fails, and the release is not built.
set -u

gui="$1"
home="$(mktemp -d)"
log="$home/smoke.log"

HOME="$home" MODIFILE_HOME="$home/data" MODIFILE_SMOKE_TEST=1 \
	xvfb-run -a timeout 120 "$gui" >"$log" 2>&1
code=$?

echo "---- output (last 60 lines) ----"
tail -60 "$log"
echo "--------------------------------"

if [ "$code" -eq 0 ] && grep -q "modifile smoke test: the window loaded" "$log"; then
	echo "Smoke test passed: the app started and loaded its window."
	exit 0
fi

if [ "$code" -eq 124 ]; then
	echo "::error::The app did not finish loading its window within 120 s."
else
	echo "::error::The app exited with code $code before its window loaded."
fi
crash="$home/data/app-crash.log"
[ -f "$crash" ] && { echo "---- app-crash.log ----"; cat "$crash"; }
exit 1
