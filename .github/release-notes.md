First public release.

- **Take Screenshot** button in the Hachimi menu: closes the menu, auto-scrolls the list, stitches it and saves a PNG to `Pictures\Long Screenshots`.
- Hotkeys: F9 (auto-scroll capture), F8 (capture while you scroll yourself).
- Detects the scrolling list by what moves, so animated banners and buttons aren't stitched in. Output is cropped to the dialog.
- Saves a normal screenshot if nothing scrolls.

Install: copy `hachimi_longshot.dll` into the game folder and add it to `windows.load_libraries` in `hachimi\config.json`. See the README.

Only reads frames through Hachimi's present callback; adds no hooks. Auto-scroll sends normal mouse-wheel input. Using Hachimi is against the game's ToS, so use at your own risk.
