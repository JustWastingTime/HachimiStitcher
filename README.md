# Hachimi Stitcher

A long (scrolling) screenshot plugin for Hachimi Edge on Windows.
Click one button and it scrolls a list in the game, captures it and stitches everything into one tall PNG:
skill lists, the Inspiration tab, race results and similar screens.

<img src="docs/example_skills.png" width="320" alt="Example: a full skill list stitched into one image">

## Disclaimer

Hachimi itself modifies the game client and is against the game's Terms of Service. Using Hachimi or any
of its plugins, including this one, is at your own risk. This project is not affiliated with Hachimi Edge
or the game's developers.

## What it does (and doesn't do)

- **Only reads frames.** Hachimi already hooks DirectX `Present` to draw its own menu, and it lets plugins
  register a callback there. This plugin uses that callback to copy the finished frame, the same way a
  screen recorder would.
- **Adds no hooks.** It installs no hooks of its own and never writes game memory or game files.
  Hachimi's menu is drawn after the callback, so it never shows up in captures.
- **Effective skill points read game data, read-only.** For the header on Skills tab screenshots (on by
  default, can be turned off), it asks Unity for the open UI components, reads which veteran the open
  screen holds and that veteran's skill ids through Hachimi's il2cpp API, and reads skill costs from the
  game's `master.mdb` file (opened read-only). If the screen doesn't hold the veteran directly, it
  matches the stats and rank score shown on screen against your veteran list. The only game method it
  calls is the data manager's `Instance` getter, and it changes nothing. Turn the
  setting off and the plugin goes back to only reading frames.
- **Auto-scroll sends normal mouse input.** Scrolling uses ordinary Windows mouse-wheel input
  (`SendInput`), only while the game window is focused. To close Hachimi's menu it posts Hachimi's own
  menu key, which Hachimi handles itself and doesn't pass to the game. The F8 manual mode sends no input.
- **Files it reads:** the game's `master.mdb` (skill costs, read-only), only for the effective skill
  points header.
- **Files it writes:** `longshot.cfg` (settings) in Hachimi's folder, and PNGs in
  `%USERPROFILE%\Pictures\Long Screenshots` or the save folder you pick in Settings. It also puts a copy
  of the image on the Windows clipboard (can be turned off).

## Install

1. Download `hachimi_longshot.dll` from the [latest release](../../releases/latest).
2. Copy it into the game folder (next to the game's `.exe`).
3. Open `hachimi\config.json` in the game folder and add the DLL to `windows.load_libraries`:
   ```json
   "windows": {
     "load_libraries": ["hachimi_longshot.dll"]
   }
   ```
   Keep any other settings already in the `windows` block.
4. Start the game. A **Long Screenshot** section appears in the Hachimi menu.

## Use

1. Open the screen you want with the list scrolled to the top.
2. Open the Hachimi menu and click **Take Screenshot**.
3. The menu closes, the list scrolls to the end, and a notification tells you where the PNG was saved.

Details:

- The mouse wheel is sent where the mouse points. If you leave the mouse where the button was, the plugin
  first moves it to the game's list panel on the left (29% across, 65% down the window; adjustable under
  **Settings**). You can also hover the list yourself during the short pause after clicking.
- If nothing scrolls (or the screen has no list), a normal single screenshot is saved instead.
- **Inspiration tab:** for umas used as a parent, the list continues with an *Inspiration History*
  section. The capture stops when it reaches that section and the image ends after the last spark group.
- **Effective skill points:** on an uma's details screen with the **Skills** tab open, the screenshot gets
  a header row between the tabs and the skill list: *Skills ... Effective Skill Points: 4,260*. That's
  what the uma's skills would cost at full price (no hint discounts), counting the lower tiers each skill
  builds on: a gold skill counts its white version too (Professor of Curvature = Corner Adept ○ +
  Professor of Curvature), a ◎ skill counts its ○, an evolved skill counts the skill it evolved from,
  inherited uniques count their cost and the uma's own unique counts 0. Other screens are left alone.
  If the plugin can't tell which uma is open, the screenshot is saved without the header and the
  notification says why.
- **Open screenshots folder** opens the output folder.
- Hotkeys in game (defaults): **F9** takes a screenshot the same way as the button, from wherever the
  mouse points (press again to stop early). **F8** starts and stops a capture where you scroll yourself.
- **Settings** is a collapsible section with three parts:
  - **Keybinds:** click **Change** next to an action and press the new key (Esc cancels). Binding a key
    already used by the other action swaps them. Hachimi's own menu key can't be used. **Reset to F8 / F9**
    restores the defaults.
  - **Saving:** **Add effective skill points to Skills tab screenshots** (on by default) turns the header
    on or off. **Also copy the screenshot to the clipboard** (on by default) puts each saved image on the
    clipboard so you can paste it straight into Discord, Paint and so on. It's copied as both PNG and
    bitmap, so apps that only take one of them still work. The save folder can be any path, including
    variables like `%USERPROFILE%\Desktop`. Leave it empty (or click **Use default folder**) for
    `Pictures\Long Screenshots`. The folder is created if needed.
  - **Scrolling:** scroll point, wheel notches per step, wait time per step, manual capture interval.
- All settings are saved in `longshot.cfg` and remembered between sessions.

## How it works

1. **Find the list.** Consecutive frames are compared to find the rows that actually *move* with the
   scroll: each row must match the previous frame at the scroll offset, clearly better than at other
   offsets. Animated parts (race banners, button shines) change but don't move, so they're left out.
   The columns are where anything changed within those rows, so blurred menus beside the dialog are ignored.
2. **Line frames up.** Frames are aligned inside that rectangle with a coarse-to-fine search for the
   vertical shift. This handles pauses, scrolling back and bouncing at the end of the list.
3. **Keep only what's needed.** Frames about half a list-height apart are kept, plus the furthest point
   reached, so memory stays bounded (max 120 frames).
4. **Compose.** The output is cropped to the list plus a small margin. Everything above the list (title,
   stats, tabs) comes from the first frame and everything below (Close button) from the last. Each list
   row is taken from the frame where it sat nearest the middle of the list. Height is capped at 60,000 px.
5. **Sections.** If the list starts with a full-width green section bar (like *Sparks*) and a second one
   appears (like *Inspiration History*), the image is cut just above the second bar.
6. **Ends.** Lists spring a little past their end and back. Frames caught mid-bounce show empty space,
   so the final resting frame defines where the list ends.

## Limits

- Windows (Direct3D 11) only. Hachimi's present callback doesn't exist on Android.
- Animated content inside the list may look slightly different where frames meet.
- Sideways-scrolling lists aren't supported.
- The effective skill points header is in English and uses base costs from the installed game data.

## Build

```sh
# On Windows (MSVC toolchain)
cargo build --release

# Cross-compiling from Linux (needs mingw-w64)
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

The DLL ends up in `target/<target>/release/hachimi_longshot.dll`.

### Tests

```sh
cargo test --release
```

The stitching, effective SP and header tests run on any OS. The SP test rebuilds the skill chains of a
real uma and checks the total against another tool's number (4,260).
The stitching tests They replay real game screens (`tests/data`) scrolled in wheel steps,
uneven manual steps and with a bounce, plus race results with an animated banner and the Inspiration tab
with an animated Close button, an end-of-list bounce with a moving backdrop, and an Inspiration tab
that continues into Inspiration History. Every list row of
the output is checked against the real list.

## Credits

- **Hachimi Edge** by kairusds and contributors, which provides the plugin API this builds on. Its
  README asks people not to link to it from public sites, so it's credited here by name only.

- **Rounded M+ 1c** font (Latin subset) by the Rounded M+ Project Authors, used for the header text,
  under the [SIL Open Font License 1.1](assets/OFL-mplus-rounded.txt).

## License

[GNU GPL v3.0 or later](LICENSE), the same license as Hachimi Edge. The plugin doesn't copy Hachimi's
code, but it mirrors Hachimi's plugin API (function names and signatures) to talk to it, so it uses the
same license to be safe.
