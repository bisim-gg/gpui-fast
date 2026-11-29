# gpui-pre compatibility crates

[GPUI Kit](https://github.com/longbridge/gpui-kit) depends on GPUI through the
`gpui-pre-*` snapshots on crates.io, and Cargo's `[patch]` only replaces a
package with one of the same name and a version that meets the requirement.
The crates here carry exactly those names and the version GPUI Kit pins, and
each re-exports this repository's crate of the same library name
(`pub use gpui_fast::*`), so an application on GPUI Kit, from crates.io or git
alike, runs on gpui-fast with:

```toml
[patch.crates-io]
gpui-pre = { git = "https://github.com/longbridge/gpui-fast" }
gpui-pre-platform = { git = "https://github.com/longbridge/gpui-fast" }
gpui-pre-macros = { git = "https://github.com/longbridge/gpui-fast" }
gpui-pre-sum-tree = { git = "https://github.com/longbridge/gpui-fast" }
# and gpui-pre-web / gpui-pre-reqwest-client when the graph has them
```

Each crate exposes the same features as the gpui-pre crate it stands in for,
forwarded to ours. Nothing else lives here: gpui-fast's own crates keep
upstream's names and versions.

GPUI Kit compiles different code for GPUI Fast than for the gpui-pre
snapshot (scroll layers, `paint_layer` with bounds), behind its own
`gpui-fast` feature, and that code is the one that fits this repository's
API. So an application turns the feature on, which makes GPUI Kit also ask
for the crates.io `gpui-fast`, `gpui-fast-platform` and `gpui-fast-web`.
Those three are here too, under the same names and the version GPUI Kit asks
for, and are patched in the same way:

```toml
[dependencies]
gpui-kit = { version = "0.11.0", features = ["gpui-fast"] }

[patch.crates-io]
# the gpui-pre crates above, and:
gpui-fast = { git = "https://github.com/bisim-gg/gpui-fast", branch = "bisim" }
gpui-fast-platform = { git = "https://github.com/bisim-gg/gpui-fast", branch = "bisim" }
gpui-fast-web = { git = "https://github.com/bisim-gg/gpui-fast", branch = "bisim" }
```

`cargo tree` then shows one engine, this repository's `gpui`. Without the
feature, GPUI Kit's gpui-pre code paths fail to compile against it
(`paint_layer` takes two arguments here).

Things to keep in mind:

- The version is the snapshot GPUI Kit pins, `=0.3.14` today, and `0.1.19`
  for the `gpui-fast` crates. When GPUI Kit moves to newer ones, move every
  crate here with it; until then Cargo warns that the patch was not used and
  keeps the crates.io copy.
- `gpui-fast`'s `windows-manifest-provided-by-host` is accepted and not
  forwarded. GPUI Kit turns it on because on crates.io the gpui-pre crate
  embeds the Windows manifest; patched here, both are this repository's
  `gpui`, so forwarding it would leave the exe with no manifest at all.
- gpui-pre rewrites the `gpui::` paths its macros emit to `::gpui_kit::`, and
  gpui-fast's macros do not. A crate that depends on GPUI Kit alone aliases it
  at its root: `extern crate gpui_kit as gpui;`.
