# Songs

Code: `ui/songs-sheet.slint`, `src/songs.rs`, `ios/Kuragari/Browse/Songs.swift`

Rules for every screen are in [DESIGN.md](../DESIGN.md), animations that every screen has
in [motion.md](motion.md).

The openings and endings of an anime, from the sliders' menu and
from the player's settings menu: a sheet of 560 px with the anime's name under its title.
Each song is a row: its name, and small under it the artist, number and episodes. A click
does what "Picking a song" in Settings says: find it on Spotify or YouTube, or copy its
name, as it always does without internet. The row shows which with that service's icon or
the copy icon under the pointer (on the iPhone always), in plain white and Spotify's at
21 px, as the services ask for. "…" has the other two and doesn't change the setting.
With songs of other episodes or seasons in the same entry,
"In this episode" or "In this season" comes first and "Other songs" after it, in the
accent like the headings of Watch Together, whose title row it has too. Under the list is the
switch "Show songs while playing" ([the note in the player](up-next.md#the-song)).
When it isn't known which anime it is, it says so and names Fix match. Left open in the
player, it goes on with the songs of the next episode.
