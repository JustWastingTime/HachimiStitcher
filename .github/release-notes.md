Custom keybinds and a tidier Settings section.

- **Settings** is now a collapsible section (instead of a checkbox), split into **Keybinds**, **Save folder** and **Scrolling**.
- **Keybinds:** click **Change** next to "Take screenshot (auto-scroll)" or "Manual capture" and press the new key; Esc cancels. Binding a key that the other action already uses swaps them. Hachimi's menu key is refused. **Reset to F8 / F9** restores the defaults. Keybinds are remembered between sessions.
- Notifications now name your chosen keys.

Install: copy `hachimi_longshot.dll` into the game folder, replacing the old one. See the README for first-time setup.

Only reads frames through Hachimi's present callback; adds no hooks. Auto-scroll sends normal mouse-wheel input. Using Hachimi is against the game's ToS, so use at your own risk.
