#!/bin/sh
# Every file in compile_fail/ must be rejected by the compiler, and the error
# must contain the text after `//~` on its first line.
cd "$(dirname "$0")" && cargo build --offline -q || exit 1
D=target/debug
PM=$D/libpartial_borrows.so
LIB=$D/libdemo_lib.rlib
fail=0
for f in compile_fail/*.rs; do
    want=$(head -1 "$f" | sed 's|^//~ ||')
    out=$(rustc --edition 2021 --crate-type bin --emit metadata -o /tmp/pb_cf.rmeta \
          -L $D --extern partial_borrows=$PM --extern demo_lib=$LIB "$f" 2>&1)
    if [ $? -eq 0 ]; then echo "FAIL (compiled)   $f"; fail=1
    elif ! printf '%s' "$out" | grep -qF -- "$want"; then echo "FAIL (other error) $f"; printf '%s\n' "$out" | head -15; fail=1
    else echo "ok   $f  [$want]"; fi
done
exit $fail
