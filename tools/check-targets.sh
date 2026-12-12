#!/bin/sh
# check-targets.sh [TARGET…]: `cargo check` of the code and its tests for the
# other systems, from this one, with no SDK of theirs: only ring has C to
# compile, and a check only needs its archive to exist. Its few headers are
# stubbed in target/xcheck; lib.exe's arguments are handed to ar.
#
#   rustup target add x86_64-pc-windows-msvc x86_64-unknown-linux-gnu
#   cargo fetch --target x86_64-pc-windows-msvc --target x86_64-unknown-linux-gnu  # their crates, once
#   sh tools/check-targets.sh
set -e
R=$(cd "$(dirname "$0")/.." && pwd)
D=$R/target/xcheck
mkdir -p "$D"
printf '#define assert(x) ((void)0)\n' > "$D/assert.h"
printf '#include <stddef.h>\nvoid *memcpy(void *, const void *, size_t);\nvoid *memset(void *, int, size_t);\nint memcmp(const void *, const void *, size_t);\nvoid *memmove(void *, const void *, size_t);\n' > "$D/string.h"
printf '#include <stddef.h>\nvoid abort(void);\nunsigned long _byteswap_ulong(unsigned long);\nunsigned long long _byteswap_uint64(unsigned long long);\nunsigned short _byteswap_ushort(unsigned short);\n' > "$D/stdlib.h"
cat > "$D/lib.sh" <<'EOF'
#!/bin/sh
out=; files=
for a in "$@"; do case $a in -out:*) out=${a#-out:};; -*) ;; *) files="$files $a";; esac; done
exec ar crs "$out" $files
EOF
chmod +x "$D/lib.sh"
export CFLAGS_x86_64_pc_windows_msvc="-ffreestanding -I$D" AR_x86_64_pc_windows_msvc="$D/lib.sh"
export CC_x86_64_unknown_linux_gnu=clang CFLAGS_x86_64_unknown_linux_gnu="--target=x86_64-linux-gnu -ffreestanding -I$D" AR_x86_64_unknown_linux_gnu=ar
cd "$R"
for t in ${@:-x86_64-pc-windows-msvc x86_64-unknown-linux-gnu}; do
  echo "== $t"
  cargo check --offline --tests --target "$t"
done
