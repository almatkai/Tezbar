# gpui_apple, with holes and rolled lists

`crates/gpui_apple` of [Zed](https://github.com/zed-industries/zed) at the revision named in
`Cargo.toml`, Apache-2.0. Changes, all marked `Tezbar:`

- `src/metal_renderer.rs`: a quad of the hue `-7` takes away what was painted under it. Menus on
  Liquid Glass use it: the glass itself lies behind the window's content and shows through there.
- `src/metal_renderer.rs`, `src/shaders.metal`: a pair of quads of the hues `-8` and `-9` around the rows
  of a list roll its two ends away like paper on a drum (`tezbar_ui::roll`), and a quad of the hue
  `-10` frosts what was painted under it (`tezbar_ui::glass::over`). A pair of the hues `-11` and `-12`
  around the label of a button bends it as the button is drawn out (`tezbar_ui::liquid`).
- `build.rs` finds the sources of `gpui` in Cargo's checkout.
- `Cargo.toml` spells out what it took from Zed's workspace.

When the revision of `gpui` changes, copy the crate anew and apply these changes to it.
