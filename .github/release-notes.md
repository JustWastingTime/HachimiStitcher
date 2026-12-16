Fix: effective skill points still missing (v0.11.1).

- The screen scan threw away its results whenever more than 1,000 UI components were active, which is normal on the uma details screen. So the plugin saw nothing on screen ("0 texts read") and couldn't add the header. The limit is now high enough for real screens.
- If a list is ever too long to read, Hachimi's log now says so instead of failing silently.

Install: copy `hachimi_longshot.dll` into the game folder, replacing the old one.

Reads game data read-only (no hooks, no writes); the only game method called is the data manager's Instance getter. Turn the header off in Settings → Saving to go back to only reading frames. Using Hachimi is against the game's ToS, so use at your own risk.
