Fix: effective skill points missing on some uma details screens.

- On some details screens (for example right after finishing a career) the plugin couldn't tell which uma was open, so the header was left out with "no uma details screen is open".
- It now falls back to matching the stats and rank score shown on screen against your veteran list, and adds the header from that uma's skills.
- If it still can't tell, Hachimi's log lists the screen's components and the numbers it saw, to help fix it.

Install: copy `hachimi_longshot.dll` into the game folder, replacing the old one.

Reads game data read-only (no hooks, no writes); the only game method called is the data manager's Instance getter. Turn the header off in Settings → Saving to go back to only reading frames. Using Hachimi is against the game's ToS, so use at your own risk.
