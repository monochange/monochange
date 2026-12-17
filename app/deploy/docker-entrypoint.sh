#!/usr/bin/env sh
set -eu

if [ -n "${OP_SERVICE_ACCOUNT_TOKEN_FILE:-}" ]; then
	OP_SERVICE_ACCOUNT_TOKEN="$(cat "${OP_SERVICE_ACCOUNT_TOKEN_FILE}")"

	if [ -z "${OP_SERVICE_ACCOUNT_TOKEN}" ]; then
		echo "1Password service account token file is empty" >&2
		exit 1
	fi
	export OP_SERVICE_ACCOUNT_TOKEN
	unset OP_SERVICE_ACCOUNT_TOKEN_FILE
fi

if [ "$(id -u)" -eq 0 ]; then
	exec setpriv --reuid=app --regid=app --init-groups \
		--bounding-set=-all --inh-caps=-all --ambient-caps=-all --no-new-privs -- "$0" "$@"
fi

if [ "${MONOSECRET_PROFILE:-}" = cloud ]; then
	[ "${DATABASE_URL:-}" = "sqlite:///data/app.db" ] || {
		echo 'Unexpected Cloud database path' >&2
		exit 1
	}
	export MONOSECRET_PROFILE=cloud HOME=/tmp
	: "${JWT_SECRET:?preserve the existing signing key}"
	: "${TOKEN_ENCRYPTION_KEY:?preserve the existing encryption key}"
	: "${GITHUB_CLIENT_ID:?set the GitHub client id}"
	: "${GITHUB_CLIENT_SECRET:?set the GitHub client secret}"
	case "${RESTIC_REPOSITORY:-}" in
	s3:https://* | rest:https://* | b2:* | azure:* | gs:*) ;;
	*)
		echo 'Cloud requires an off-volume backup repository' >&2
		exit 1
		;;
	esac

	if [ ! -e /data/app.db ]; then
		cloud-data restore /data/app.db "${MONOCHANGE_RESTORE_ID:?initial import required}" "${MONOCHANGE_RESTORE_SHA256:?snapshot digest required}"
	fi
	cloud-data backup /data/app.db
	cloud-data watch /data/app.db &
fi
exec "$@"
