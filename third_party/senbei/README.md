# Senbei, as sins has it

The part of [Senbei](https://github.com/Momoko-Ayase/Senbei) that unpacks an EXE that is packed
with CrackProof, as one crate with one function, `unpack`.

sins unpacks a packed program of a game with it when it starts the game, and runs what it
unpacks to: see `crates/plugins/src/crackproof.rs`.

## Where it comes from

Commit `e2a7a58769520924eeeaad9dd9380f5647977a9f` of Senbei, version 1.4.1. How a program is
unpacked is as it is there, step for step. What sins has no use for is not here: DLLs, Android,
inspecting and checking files, profiles and traces, progress, and messages in several languages.

| Here | In Senbei |
|---|---|
| `src/lib.rs`, `error.rs`, `preflight.rs`, `parallel.rs`, `layout/` | the same in `senbei-engine/src/windows` |
| `src/exe/` | `senbei-engine/src/windows/exe/pipeline.rs` and `pipeline/pe32.rs` |
| `src/crypto/` | `senbei-crypto/src/windows` |
| `src/pe.rs` | `senbei-pe/src/lib.rs` |

One thing is different: an unpacked EXE keeps its table of base relocations and its
`DllCharacteristics`. Senbei takes both away, so that Windows loads the file where it asks to be.
sins puts the program into a process that Windows has made of the packed file, at an address of
Windows' choosing, and has to move it there by that table.

To take something from a later Senbei, make the same change here, and compare what both make of
packed programs: it has to be the same, byte for byte.

## License

This modified version of Senbei is licensed under
[AGPL-3.0-only](LICENSE).

The [Senbei Plugin Exception for sins](LICENSE-EXCEPTION)
grants additional permission for independent plugins
interacting with sins through its documented public plugin
interfaces.

The exception does not change the license of Senbei or
its modifications.

It is `exceptions/sins.txt` of Senbei, as of commit `8fd6c443e8070043df87e9c74f4eeb0a0addd6bb`. What
sins has changed here is under the same license, with the same exception.
