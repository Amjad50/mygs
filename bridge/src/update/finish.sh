# Runs outside the app, which it ends: quit MyGS with its tray and host, put an unpacked download
# in place, start the app again. A quit that MyGS refuses leaves everything as it was and shows it.
# $1 the installed program, $2 the unpacked download or nothing, $3 the log, then what starts the app.
unset MYGS_MANAGED_STDERR
exec </dev/null >>"$3" 2>&1
if "$1" --tray --quit && [ -n "$2" ]; then
	# A program of the old version may take a moment to end.
	tries=0
	until env -u DISPLAY -u WAYLAND_DISPLAY "$2/install.sh"; do
		tries=$((tries + 1))
		[ "$tries" -lt 5 ] || break
		sleep 1
	done
	rm -rf "$2"
	rmdir "${2%/*}"
fi
shift 3
exec "$@"
