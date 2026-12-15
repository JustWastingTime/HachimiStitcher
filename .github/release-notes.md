Effective skill points on Skills tab screenshots.

- Screenshots of an uma's **Skills** tab now get a header row under the tabs: *Skills ... Effective Skill Points: 4,260*.
- Effective skill points are what the uma's skills would cost at full price, counting the lower tiers each one builds on: a gold skill includes its white version, a ◎ skill its ○, an evolved skill the skill it came from. Inherited uniques count their cost; the uma's own unique counts 0. Hint discounts aren't applied.
- Turn it off in **Settings → Saving** with **Add effective skill points to Skills tab screenshots**. It's on by default.
- If the plugin can't tell which uma is open, the screenshot is still saved, without the header, and the notification says why. The reason is also written to Hachimi's log.

Install: copy `hachimi_longshot.dll` into the game folder, replacing the old one. See the README for first-time setup.

How it gets the numbers: it reads which veteran the open screen shows, and that veteran's skill ids, through Hachimi's il2cpp API (read-only, no game methods called, no hooks), and reads skill costs from the game's own `master.mdb` (read-only). With the setting off, the plugin only reads frames as before. Auto-scroll sends normal mouse-wheel input. Using Hachimi is against the game's ToS, so use at your own risk.
