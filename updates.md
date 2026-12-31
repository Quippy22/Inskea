# What's New in Inskea

## v3.6.0
### Navigation, Search & Productivity
- Command palette (`Ctrl+K`): Fuzzy-search tools, editing actions, exports, view toggles, settings, and frames from anywhere on the canvas.
- Find text on canvas (`Ctrl+F`): Search across text boxes, frames, charts, and embedded labels with live match stepping and automatic camera centering.
- Interactive minimap: Live bottom-right board overview with click-and-drag viewport panning and a toggle in settings.
- Viewport zoom shortcuts: Frame the entire drawing with `Shift+1`, zoom to the current selection with `Shift+2`, and reset zoom to 100% with `Shift+0`.
- Redesigned help & settings: Type-to-search keyboard shortcuts modal (`?`), a larger centered Settings screen in the Main Menu (hosting themes, workspace preferences, version, and updates), and a minimal canvas settings dropdown.

### Drawing, Styling & Asset Editing
- Connector text labels: Double-click any connector to add or edit a label, choose Start / Mid / End placement, adjust its dedicated font size, and move connected shapes without changing label size.
- Style eyedropper & copy/paste style: Sample styles directly from elements with `I` or copy and paste styles across selections with `Alt+C` / `Alt+V`.
- Element locking & transforms: Lock or unlock elements with `Ctrl+L` (`Ctrl+Shift+L` unlocks all) and flip selections horizontally or vertically with `Shift+H` / `Shift+V`.
- Image cropping & aspect-ratio lock: Non-destructive Left/Right/Top/Bottom image cropping and corner aspect-ratio locking persisted in `.skea` v16 and reflected in SVG and PDF exports.

### Import, Export & Reliability
- Mermaid, Markdown & SVG import: Convert pasted or imported Mermaid flowcharts, Markdown outlines, and basic SVG shapes into native editable Inskea elements and bound connectors.
- Clipboard export & organized Export menu: Copy selections directly as PNG or SVG to the clipboard, with Export categories grouped into clean `Clipboard`, `PNG`, `SVG`, and `PDF` submenus.
- Drawing over shapes and images: Stopped interior connector snapping from hijacking lines and arrows drawn inside rectangles or on top of images while preserving edge midpoint snapping.
- Windows updater & toast polish: Standalone Windows `.exe` builds now update in place and NSIS updates install cleanly on exit, with redesigned toast notifications offering a direct install button when an update is ready.

## v3.5.1
### Performance & Memory Efficiency
- Lower memory footprint: Shrunk element storage with boxed heavy variants, replaced full baseline scene copies with a 32-byte dirty-check digest, and bounded thumbnail and file caches.
- Faster canvas & spatial engine: Switched spatial chunks to contiguous metadata with cached z-order keys, O(1) group/frame/connector indices, zero-clone move undo, and faster smart guides, freehand paths, and text wrapping.
- Multi-threaded library & streaming export: Parallelized desktop board scanning with `rayon` and stat caching, and switched SVG/PDF exports to streaming writers.

### Fixes & Reliability
- Zoomed-out drag rendering: Padded SVG repaint bounds per zoom tier so moving objects while zoomed out no longer leaves stroke trails or clipped edges.
- Selection, text & UI fixes: Fixed UTF-16 `Tab` insertion panics, handle hit-testing and drag rollback edge cases, listener leaks, and alignment/styling bugs.
- Serialization, PDF & desktop hardening: Improved `.skea`/CSV/data-URL handling, hardened PDF path, chart, WinAnsi, and image fallbacks, and tightened desktop CSP and file staging.

## v3.5.0
### Performance & Responsiveness
- Smoother canvas interaction: Eliminated per-frame scene clones and reactive DOM churn during panning, zooming, and dragging.
- Faster scene & connector operations: Switched intra-chunk lookups to O(1) indexing with zero-clone connector snapping and syncing.
- Lighter file I/O & Main Menu: Streamed element counts when listing boards, switched binary saves to base64 transfer, and avoided unnecessary clones during `.skea` save, load, and thumbnail rendering.

### Connectors, Export & Reliability
- Multi-select connector rotation: Elbow connectors and multi-point connectors between selected shapes now rotate rigidly with the selection and stay editable in their rotated frame.
- Richer PDF export: Vector PDF exports now preserve all stroke dash patterns and render embedded text labels.
- Canvas & memory fixes: Fixed Escape/drag cancellation edge cases, unified text-edit entry, fixed image blob cache leaks, and included Frame header badges in spatial hit-testing and culling.

## v3.4.0
### Desktop Main Menu & Board Library
- Visual board gallery: Browse `.skea` drawings from your active save directory with live 16:10 theme-aware thumbnails or custom cover images.
- Pinning, search, and quick-open: Pin favorite boards to the top, filter by name or pinned status (`All` / `Pinned`), and quick-open the top 3 boards with `Ctrl+1 / 2 / 3`.
- Safe file management: Inline rename (`F2` or double-click), delete confirmation with a 5-second undo bar, and synchronized pin, timestamp, and cover metadata.
- Keyboard navigation & settings: Toggle the menu with `Ctrl+H`, focus search with `Ctrl+F` or `/`, navigate cards with arrow keys and `Enter`, configure your default save directory, and choose whether Inskea launches into the Main Menu or a blank canvas.

### What's New Improvements
- Foldable version tiles: Release notes collapse into clean version cards with a rich markdown parser for inline formatting, lists, and code blocks.

## v3.3.0
### Spatial Indexing & Zoomed-Out Performance
- Zoomed-out Level-of-Detail (LOD): Automatically culls sub-pixel elements and tiny text, replaces small text with lightweight placeholders, decimates dense freehand strokes, and simplifies miniature frames and charts when zoomed out.
- Faster spatial queries: Hit-testing, marquee selection, frame containment, and smart-guide target collection query spatial chunks directly without cloning elements.
- Smoother panning: Cached chunk bounds, overscan visible-window caching, and buffer reuse eliminate per-frame allocations during pan and zoom.

## v3.2.1
### Canvas & Text Editing Improvements
- Text editing shortcuts: Double-click or press `Ctrl+T` to edit text elements on the canvas.
- Auto-return to pan: Optional setting to automatically switch back to the pan tool after drawing or editing.
- Streamlined settings: Removed redundant panel placement controls from the settings modal in favor of dock snapping.

## v3.2.0
### Modular Workspace & Snappable Panels
- Freeform dock snapping: Drag and snap the Tools dock, Shapes styling panel, and Main Toolbar to any of the 4 screen zones (Top, Bottom, Left, Right).
- Dynamic orientation morphing: Panels seamlessly pivot between vertical and horizontal configurations when moved to top or bottom edges.
- Horizontal styling ribbon: The styling panel transforms into an ultra-wide, low-profile horizontal ribbon when docked at the top or bottom.
- Cursor anchor precision: The grab point on the drag handle stays mathematically locked to the cursor even as panels rotate.
- Live snap previews: Clean continuous outline highlights project destination zones before releasing.
- Fluid FLIP transitions: Smooth physics-driven slide animations transition panels directly into their resting snap spots.
- Persistent workspace: Customized panel arrangements are automatically saved and restored in settings across sessions.

### Brand Opening Experience & Vector Animations
- Animated logo intro: High-fidelity vector splash screen based on the technical drafting compass, rotating circle, and pen drawing the wave underline.
- Reusable logo components: Lightweight, configurable vector logo animations for loading states, dialogs, and loaders.
- Seamless canvas dissolve: The splash screen smoothly dissolves away once settings, fonts, and storage have loaded.

### Smart Clipboard Paste
- Text paste: Pasting clipboard text automatically spawns formatted text elements right at the mouse cursor.
- Image paste: Pasting clipboard images immediately places new visual assets directly on the canvas without file dialogs.
- Native & web paste: Consistent clipboard handling across Tauri desktop and browser environments.

### Polished UI & Micro-Interactions
- Directional panel entrances: Styling panels expand and slide smoothly from center or edge origins depending on dock placement.
- Fluid menus: Dropdowns for settings, gallery, and catalogue feature soft scale-in and backdrop fades.
- Minimal defaults: Fresh installations start on a pristine canvas with clean, distraction-free defaults.
