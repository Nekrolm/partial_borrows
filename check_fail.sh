#!/bin/sh
# Every file in compile_fail/ must be rejected by the compiler. The comment
# lines at the top of a file say what the output has to look like:
#   //~ text     the output must contain this text
#   //~! text    the output must not contain this text
# The first line is always a `//~` line.
cd "$(dirname "$0")" && cargo build --offline -q || exit 1
D=target/debug
PM=$D/libpartial_borrows.so
LIB=$D/libdemo_lib.rlib
fail=0
for f in compile_fail/*.rs; do
    out=$(rustc --edition 2021 --crate-type bin --emit metadata -o /tmp/pb_cf.rmeta \
          -L $D --extern partial_borrows=$PM --extern demo_lib=$LIB "$f" 2>&1)
    if [ $? -eq 0 ]; then echo "FAIL (compiled)   $f"; fail=1; continue; fi
    bad=
    case $(head -1 "$f") in '//~ '*) ;; *) bad="no //~ line at the top";; esac
    while IFS= read -r line; do
        case $line in
            '//~! '*) want=${line#//~! }
                if printf '%s' "$out" | grep -qF -- "$want"; then bad="unexpected: $want"; fi ;;
            '//~ '*) want=${line#//~ }
                if ! printf '%s' "$out" | grep -qF -- "$want"; then bad="missing: $want"; fi ;;
            *) break ;;
        esac
    done < "$f"
    if [ -n "$bad" ]; then echo "FAIL ($bad) $f"; printf '%s\n' "$out" | head -20; fail=1
    else echo "ok   $f  [$(head -1 "$f" | sed 's|^//~ ||')]"; fi
done
exit $fail
