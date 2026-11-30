Adds a save folder setting.

- **Settings → Save folder:** type any folder path (environment variables like `%USERPROFILE%\Desktop` work). It's remembered between sessions and created if it doesn't exist. Leave it empty or click **Use default folder** to go back to `Pictures\Long Screenshots`.
- **Open screenshots folder** and the "saved to" notification follow the chosen folder.

Install: copy `hachimi_longshot.dll` into the game folder, replacing the old one. See the README for first-time setup.

Only reads frames through Hachimi's present callback; adds no hooks. Auto-scroll sends normal mouse-wheel input. Using Hachimi is against the game's ToS, so use at your own risk.
