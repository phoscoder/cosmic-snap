# Cosmic Snap

> *Perfectly balanced, as all screenshots should be.* 🫰

A small screenshot annotator for the [COSMIC](https://system76.com/cosmic) desktop, written in Rust.
Freeze the screen, drag a region, and annotate it in place with a floating toolbar.

The binary is called `cosmic-snap`.

## Preview

| Select a region | Annotate it in place |
|---|---|
| ![Floating toolbar under the selected region](docs/preview/toolbar.png) | ![An annotated screenshot](docs/preview/annotated.png) |
| The floating toolbar sits right under your selection. | Arrows, lines, shapes, markers, text, highlights and blur, drawn straight onto the frozen screen. |

## Features

- Frozen-screen region selector with crosshair guides and a live size readout (click for full screen)
- In-place editing: the selection stays bright, the rest of the screen is dimmed
- Resize tool: drag handles on the selection's edges and corners to grow or crop it, or drag inside to move it; annotations stay put
- Pointer tool: click a shape to select it, drag to move it, drag its handles to resize it, `Del` to delete it
- Tools: arrow, line (Shift snaps to 45°), rectangle, ellipse, freehand pen, highlighter, redact (blur), numbered markers, text
- Fill: rectangles and ellipses can be filled with any color, including see-through ones (`G` toggles fill)
- Color palette, custom color picker, mouse-wheel tool size, undo/redo
- OCR: copy all text in the selection to the clipboard (Tesseract)
- Optional backdrop: gradient padding with rounded corners, applied on export
- Copy to the clipboard (closes the app) or save it anywhere through a file dialog (opens in `~/Pictures`)
- Native COSMIC desktop notifications for copy, save, OCR and errors

## Requirements

- COSMIC desktop (Wayland)
- `cosmic-screenshot` (ships with COSMIC) for the screen capture
- `wl-clipboard` for copying
- `fontconfig` (`fc-match`) to find a UI/annotation font
- Optional, for OCR: `tesseract` and a language pack such as `tesseract-data-eng`
- Rust toolchain to build (install with [rustup](https://rustup.rs))

On Arch-based systems:

```sh
sudo pacman -S wl-clipboard fontconfig tesseract tesseract-data-eng
```

## Build and install

```sh
git clone https://github.com/phoscoder/cosmic-snap.git
cd cosmic-snap
./install.sh
```

This builds the app and installs the binary, the icon and a launcher entry under `~/.local`
(set `PREFIX=/usr/local` to install system-wide). Make sure `~/.local/bin` is on your `PATH`.

## Usage

Run `cosmic-snap` to capture the screen and select a region, or `cosmic-snap image.png` to annotate an existing image.

Bind it to a key in **COSMIC Settings → Keyboard → Keyboard Shortcuts → Custom Shortcuts**, using the full
path to the binary (for example `/home/you/.local/bin/cosmic-snap`) and a combo such as `Super+Shift+S`.

### Shortcuts

| Key | Action | Key | Action |
|---|---|---|---|
| `A` | Arrow | `Wheel` | Tool size |
| `L` | Line | `Shift` | Snap line to 45° |
| `R` | Rectangle | `O` | Copy text (OCR) |
| `E` | Ellipse | `B` | Toggle backdrop |
| `F` | Freehand | `Ctrl+Z` | Undo |
| `H` | Highlighter | `Ctrl+Shift+Z` | Redo |
| `D` | Redact | `Ctrl+C` | Copy and close |
| `C` | Numbered marker | `Ctrl+S` | Save |
| `T` | Text | `Esc` | Close |
| `V` | Resize region | `F1` | Hide the cheat sheet |
| `P` | Pointer (select, move, resize) | `Del` | Delete selected shape |
| `1`–`8` | Color | `G` | Fill on / off |

## Limitations

- Redact blurs the area heavily. Blur hides text well, but for secrets such as passwords or keys, crop them out instead.
- No window-click selection, pins, crop or scroll capture yet.
- The region selector is a fullscreen window, not a layer-shell surface.

## License

[MIT](LICENSE)
