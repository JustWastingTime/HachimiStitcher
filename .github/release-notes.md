Fixes the last rows of a list being duplicated or cut off.

- When a list hits its end it springs a little past it and back. On slower or lower-FPS setups the capture could catch frames mid-bounce, which duplicated the second-last row and cut off the last one (and the Close button). The final resting frame now defines where the list ends, and a capture always ends on that frame.
- New replay test: Inspiration tab with an end-of-list bounce, a shining Close button and a moving backdrop.

Install: copy `hachimi_longshot.dll` into the game folder, replacing the old one. See the README for first-time setup.

Only reads frames through Hachimi's present callback; adds no hooks. Auto-scroll sends normal mouse-wheel input. Using Hachimi is against the game's ToS, so use at your own risk.
