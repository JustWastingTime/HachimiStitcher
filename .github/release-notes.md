Copy screenshots to the clipboard.

- Every saved screenshot is now also copied to the Windows clipboard, so you can paste it right away (Discord, Paint, etc.). The notification says when it was copied.
- Turn it off in **Settings → Saving** with **Also copy the screenshot to the clipboard**. It's on by default and remembered between sessions.
- The image goes on the clipboard as both PNG and bitmap, so apps that only accept one of them still work. The PNG file is still saved as before.
- The **Save folder** part of Settings is now called **Saving**.

Install: copy `hachimi_longshot.dll` into the game folder, replacing the old one. See the README for first-time setup.

Only reads frames through Hachimi's present callback; adds no hooks. Auto-scroll sends normal mouse-wheel input. Using Hachimi is against the game's ToS, so use at your own risk.
