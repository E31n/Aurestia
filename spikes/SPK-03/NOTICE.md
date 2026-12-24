# Counter experiment

The script in `counters.ps1` makes a temporary copy of `rquickjs-sys` 0.15.0
and instruments `quickjs/quickjs.c` and `quickjs/quickjs-opcode.h` from
QuickJS-ng 0.18.0. The source is the [packaged sys crate at revision
65683b3](https://github.com/DelSkayn/rquickjs/tree/65683b3eb73a1818287357ddf2c3fddd23d281d4/sys).
Both are MIT licensed. The copy retains the copyright and licence notices.
No third-party source or patched binary is checked in.
