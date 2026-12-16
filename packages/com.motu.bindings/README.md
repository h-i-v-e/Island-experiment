# Motu Rust bindings

This package provides the C# declarations, native layouts, ABI validation,
handle lifetime and macOS Apple Silicon plugins for the island and building
libraries. TerraNullius references it as a local Unity package.
It has no dependency on the Motu runtime, navigation or render pipeline.

Change the native interface here alongside its Rust implementation. Rebuild
the affected library with `island-rs/deploy-unity.sh` or
`island-building/deploy-unity.sh` from Island-experiment. Both scripts install
into `Runtime/Plugins/macOS` and update the corresponding hash manifest.
Restart Unity after replacing a loaded library.

Unity mesh preparation, rendering, streaming, navigation, gameplay and editor
tools belong in the consuming project's runtime and navigation packages.
