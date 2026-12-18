Fix: effective skill points missing when the details screen is opened from the veteran list.

- With a veteran list open behind the details screen, the plugin saw every uma in the list ("40 umas are on screen") and gave up. It now picks the one whose stats and rank score are shown on the details screen.

Install: copy `hachimi_longshot.dll` into the game folder, replacing the old one.

Reads game data read-only (no hooks, no writes); the only game method called is the data manager's Instance getter. Turn the header off in Settings → Saving to go back to only reading frames. Using Hachimi is against the game's ToS, so use at your own risk.
