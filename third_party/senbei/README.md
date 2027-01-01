# Senbei, as sins has it

The part of [Senbei](https://github.com/Momoko-Ayase/Senbei) that unpacks an EXE or a DLL
that is packed with CrackProof, as one crate with one function, `unpack`.

sins unpacks a packed program of a game with it when it starts the game, and runs what it
unpacks to: see `crates/plugins/src/crackproof.rs`.

## Where it comes from

Commit `e2a7a58769520924eeeaad9dd9380f5647977a9f` of Senbei, version 1.4.1. How a program is
unpacked is as it is there, step for step. What sins has no use for is not here: Android,
inspecting and checking files, profiles and traces, progress, and messages in several languages.

| Here | In Senbei |
|---|---|
| `src/lib.rs`, `error.rs`, `preflight.rs`, `parallel.rs`, `layout/` | the same in `senbei-engine/src/windows` |
| `src/exe/` | `senbei-engine/src/windows/exe/pipeline.rs` and `pipeline/pe32.rs` |
| `src/dll.rs` | `senbei-engine/src/windows/dll/pipeline.rs` |
| `src/crypto/` | `senbei-crypto/src/windows` |
| `src/pe.rs` | `senbei-pe/src/lib.rs` |

Three things are different. An unpacked EXE keeps its table of base relocations and its
`DllCharacteristics`. Senbei takes both away, so that Windows loads the file where it asks to be.
sins puts the program into a process that Windows has made of the packed file, at an address of
Windows' choosing, and has to move it there by that table.

And whether a DLL came out whole, or has to be unpacked as an EXE is, goes by what Windows
(`src/native.rs`) or the runtime of .NET (`src/managed.rs`) needs first, and not by all the checks
that Senbei has. A DLL of .NET is
then marked as one without native code, which it was before it was packed: what changes assemblies
as files, such as the preloader of BepInEx, refuses to write one that is not.

Last, the names of the DLLs that a program imports stay as they are, and are not put in lower case.
Windows gives a DLL the name that it was asked for by, and mods look for `UnityPlayer.dll`.

To take something from a later Senbei, make the same change here, and compare what both make of
packed programs: it has to be the same, byte for byte, but for the differences above.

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
