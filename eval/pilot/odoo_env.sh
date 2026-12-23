#!/usr/bin/env bash
# Containers for generating the Odoo database. Usage: odoo_env.sh up | down | shell SCRIPT [args via env] | clock 'YYYY-MM-DD HH:MM:SS'
#
# Two containers on a private docker network that has no route out ("--internal"), no published ports.
# Both run under libfaketime and read the same clock file, so Odoo and PostgreSQL agree that "now" is the
# moment the generator is entering a document. Nothing has to be backdated afterwards.
set -euo pipefail
PILOT_DIR="${PILOT_DIR:?set PILOT_DIR to a directory outside the repository}"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
NET=pipette-pilot-net PG=pipette-pilot-pg ODOO=pipette-pilot-odoo
DB="${PILOT_DB:-pilot_odoo}"
LIB=/opt/faketime/libfaketimeMT.so.1
CLOCK="$PILOT_DIR/run/clock"

FAKE=(-e LD_PRELOAD=$LIB -e FAKETIME_TIMESTAMP_FILE=/clock/now -e FAKETIME_NO_CACHE=1
      -e DONT_FAKE_MONOTONIC=1 -e FAKETIME_DONT_FAKE_MONOTONIC=1 -e TZ=UTC
      -v "$PILOT_DIR/run/faketime:/opt/faketime:ro" -v "$CLOCK:/clock")

case "${1:-}" in
clock)
    mkdir -p "$CLOCK"; echo "$2" > "$CLOCK/now" ;;
up)
    mkdir -p "$CLOCK" "$PILOT_DIR/run/faketime" "$PILOT_DIR/run/work"; chmod 777 "$CLOCK" "$PILOT_DIR/run/work"
    if [ ! -e "$PILOT_DIR/run/faketime/libfaketimeMT.so.1" ]; then
        # the Ubuntu 24.04 build; it also loads in the Debian based postgres image
        t="$(mktemp -d "$PILOT_DIR/run/deb.XXXX")"
        (cd "$t" && apt-get download libfaketime && dpkg-deb -x libfaketime_*.deb x)
        cp "$t"/x/usr/lib/x86_64-linux-gnu/faketime/libfaketimeMT.so.1 "$PILOT_DIR/run/faketime/"
        rm -r "$t"
    fi
    [ -s "$CLOCK/now" ] || echo "2025-03-31 15:00:00" > "$CLOCK/now"; chmod 666 "$CLOCK/now"
    docker network inspect $NET >/dev/null 2>&1 || docker network create --internal $NET >/dev/null
    docker inspect $PG >/dev/null 2>&1 || docker run -d --name $PG --network $NET --user postgres --shm-size 512m "${FAKE[@]}" \
        -e POSTGRES_USER=odoo -e POSTGRES_PASSWORD=odoo -e POSTGRES_DB=postgres postgres:17 \
        -c fsync=off -c synchronous_commit=off -c full_page_writes=off -c shared_buffers=1GB \
        -c max_wal_size=4GB -c autovacuum_naptime=20s -c jit=off >/dev/null
    docker start $PG >/dev/null
    until docker exec $PG psql -U odoo -h 127.0.0.1 -d postgres -c 'select 1' >/dev/null 2>&1; do sleep 1; done
    docker inspect $ODOO >/dev/null 2>&1 || docker run -d --name $ODOO --network $NET "${FAKE[@]}" \
        -v "$HERE:/pilot:ro" -v "$PILOT_DIR/run/work:/work" --entrypoint sleep odoo:19.0 infinity >/dev/null
    docker start $ODOO >/dev/null ;;
shell)
    # PYTHONPATH stays unset; /pilot is only added by the script itself
    docker exec -i -e SEED -e STOP_AFTER -e PYTHONHASHSEED=0 $ODOO odoo shell -d "$DB" --db_host $PG --db_user odoo \
        --db_password odoo --no-http --max-cron-threads=0 --log-level="${ODOO_LOG:-error}" < "$2" ;;
odoo)
    shift; docker exec -i $ODOO odoo -d "$DB" --db_host $PG --db_user odoo --db_password odoo --no-http \
        --max-cron-threads=0 --log-level="${ODOO_LOG:-warn}" "$@" ;;
psql)
    shift; docker exec -i $PG psql -U odoo -h 127.0.0.1 -X "$@" ;;
down)
    # only what "up" created; -v removes the containers' own anonymous volumes
    docker rm -fv $ODOO $PG 2>/dev/null || true
    docker network rm $NET 2>/dev/null || true ;;
*)  sed -n 2,6p "$0"; exit 2 ;;
esac
