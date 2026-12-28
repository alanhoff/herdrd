#!/bin/sh
# Download the account build, then let herdrd maintain both executables.
install_herdrd() {
    set -eu
    base=https://github.com/alanhoff/herdrd/releases/latest/download
    exe=$(command -v herdrd || printf '%s/.local/bin/herdrd' "$HOME")
    case "$exe" in /*) ;; *) echo "Expected an absolute executable path" >&2; exit 1 ;; esac
    if [ -e "$exe" ]; then
        case $("$exe" --version) in
            herdrd\ *) ;;
            *) echo "Not a herdrd installation: $exe" >&2; exit 1 ;;
        esac
        if "$exe" update --help >/dev/null 2>&1; then
            exec "$exe" update
        fi
        printf 'Restart the previous herdrd process after installation to use the new build.\n'
    fi

    case $(uname -m) in
        x86_64) cpu=x64 ;;
        arm64|aarch64) cpu=arm64 ;;
        *) echo "Unsupported processor: $(uname -m)" >&2; exit 1 ;;
    esac
    case $(uname -s)-$cpu in
        Darwin-arm64) platform=macos-arm64 ;;
        Linux-*)
            libc=gnu
            if ldd --version 2>&1 | grep -qi musl; then libc=musl; fi
            platform=linux-$cpu-$libc ;;
        *) echo "No release for $(uname -s)-$cpu" >&2; exit 1 ;;
    esac
    archive=herdrd-$platform.tar.gz
    bin=$(dirname "$exe")
    mkdir -p "$bin"
    tmp=$(mktemp -d "$bin/.herdrd.XXXXXXXX")
    trap 'rm -rf "$tmp"' EXIT
    (
        cd "$tmp"
        curl -fsSL --proto '=https' "$base/$archive" -o "$archive"
        curl -fsSL --proto '=https' "$base/SHA256SUMS" -o SHA256SUMS
        awk -v asset="$archive" '$2 == asset {print}' SHA256SUMS > checksum
        if command -v sha256sum >/dev/null; then
            sha256sum -c checksum
        else
            shasum -a 256 -c checksum
        fi
        tar -xzf "$archive" herdrd
        ./herdrd --version
        mv -f herdrd "$exe"
    )
    "$exe" update
    printf 'Installed %s\n' "$exe"
}
install_herdrd
