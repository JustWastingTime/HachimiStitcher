Fix: Sparks lists cut off after the blue and pink rows.

- On single-column Sparks lists (the Sparks dialog and Sparks Rerolled), the wide green unique spark was mistaken for the "Inspiration History" header, so the capture stopped and cut the image there. The whole list is now captured. Leaving out Inspiration History still works.

Install: copy `hachimi_longshot.dll` into the game folder, replacing the old one.

Reads game data read-only (no hooks, no writes); the only game method called is the data manager's Instance getter. Turn the header off in Settings → Saving to go back to only reading frames. Using Hachimi is against the game's ToS, so use at your own risk.
