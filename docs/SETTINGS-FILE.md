# The settings file

What Kuragari writes with Settings > Advanced > **Export settings** and reads
with **Import settings**, on the iPhone under Settings > Backup. Both apps
read each other's files. For people who edit one by hand and for other apps
that want to read it. How to move your settings is in the
[user guide](USER-GUIDE.md#move-your-settings-to-another-computer).

It is a UTF-8 JSON file of at most 1 MB:

```json
{
  "app": "kuragari",
  "format": 1,
  "version": "0.3.0",
  "settings": {
    "skip_intro": 2,
    "sub_lang": "en,eng",
    "watched_percent": 90
  }
}
```

| Field | What it is |
|---|---|
| `app` | Always `"kuragari"`. Any other file is refused. |
| `format` | `1`. It goes up only when an older Kuragari would read the file wrongly, and a file with a higher number than Kuragari knows is refused. |
| `version` | The Kuragari that wrote it. Only information: nothing reads it. |
| `settings` | The settings by name. An export has all of them; a file may have only some. |

The names, types and values are the fields of `Prefs` in
[`src/prefs.rs`](../src/prefs.rs), where each has a comment. `Prefs::in_range`
there has the lowest and highest number of each. The iPhone app writes those it
has too under the same names. What only it has starts with `iphone_`; those
names are the fields of `File` in
[`crates/ffi/src/transfer.rs`](../crates/ffi/src/transfer.rs). Each app skips
the names of the other.

## What isn't in it

- Sign-ins, server addresses, and the client IDs of your own Simkl, AniList and MyAnimeList
  apps.
- The download folder, the audio output, the volume, and anything else picked
  in the player.
- Choices made for one title or series, corrected tracker matches, and
  downloads.

## How it is read

- A setting the file lacks stays as it is.
- So does one whose value has the wrong type or is out of range. Kuragari says
  how many there are before it imports.
- A name Kuragari doesn't know is skipped, so a file from a newer version works
  as long as `format` is the same.
- `delete_watched_hours` counts instead of `delete_watched_days`, unless it is 0. A
  file that has only the days sets the hours to 0.
- `download_not_on_cellular` counts only on a computer. The iPhone starts with it
  on and has its own, `iphone_download_not_on_cellular`.
- Of `mpv_options`, only lines that change how videos look, sound or load are taken, as
  the file may be someone else's and others can start programs or write files. Kuragari
  names those it leaves out. Such lines that are in Settings already stay, whatever the
  file has. The list is in [`src/prefs/transfer.rs`](../src/prefs/transfer.rs).
- `download_dir` is ignored: the folder is the computer's own.
- Lists and tables (`home_rows`, `library_langs`, `simkl_untracked`,
  `anilist_untracked`) are replaced as a whole. They name libraries by their
  Jellyfin id, so on another server they have no effect. `discover_rows` is
  replaced as a whole too; its rows have names like `simkl:trending-movies` and
  `anilist:season`.
