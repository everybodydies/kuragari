# Worst-case catalog

Realistic values for a media library, grouped by what the UI shows. Use the rows that apply to the fields in your table.

## Titles

| Value | Breaks |
| --- | --- |
| `That Time I Got Reincarnated as a Slime the Movie: Scarlet Bond` | Two lines in a card, three in a narrow banner |
| `I Was Reincarnated as the 7th Prince so I Can Take My Time Perfecting My Magical Ability Season 2` | The light novel title: every one-line slot, and "Season 2" is the part that gets cut |
| `Dr. Strangelove or: How I Learned to Stop Worrying and Love the Bomb` | Long film title with a colon in the middle |
| `M` / `Up` / `9` | One or two characters: tiny click targets, a number that looks like a count |
| `1917` with year `2019`, `2012` with year `2009` | Titles that read as years |
| `Supercalifragilisticexpialidocious` | One word wider than a small card |
| `葬送のフリーレン` / `나 혼자만 레벨업` | CJK and Korean: no spaces, taller glyphs, font fallback |
| `الرسالة` | Right-to-left text next to a left-to-right year and icon |
| `Đất Rừng Phương Nam` | Stacked diacritics clipped by a tight box |
| `Amélie`, `WALL·E`, `Se7en`, `Tom & Jerry`, `<Harmony/>` | Accents, middle dots, `&` and `<>` must show literally |
| `Kaguya-sama: Love Is War?` | Characters that aren't allowed in file names on Windows (downloads) |
| Two items with the same title and different years | The year is all that tells them apart |
| Empty, or the raw file name `[Group] Show - 01v2 (BD 1920x1080 x265 10bit FLAC) [A1B2C3D4]` | Unmatched items: Jellyfin shows the file name as the title |

## Episodes and seasons

| Value | Breaks |
| --- | --- |
| `S1 · E1122` | Four-digit episode numbers |
| `S2026 · E211` | Year-numbered seasons (talk shows, news) |
| Season 0, "Specials" | Treated as "no season" |
| `E1-E2` in one file | A range where one number is expected |
| `Episode 7`, or a 90-character episode title | Missing real title; long subtitle under a still |
| 1 season; 40 seasons | Season pickers that expect three to eight |
| 1 episode; 1,122 episodes | A lone card in a grid; scroll performance |
| Every episode watched; none watched | Next Up has nothing; badges on every card |

## Details

| Value | Breaks |
| --- | --- |
| No overview; a 2,000-character overview; one with line breaks | Collapsed gap, wall of text, uneven spacing |
| No year, runtime, rating or genres | Dangling " · " separators |
| `2019–2024 · 14 seasons · TV-MA · ★ 10.0 · Action, Adventure, Comedy, Drama, Fantasy` | Meta line longer than the header |
| 0, 1 and 60 cast members | Row title over nothing; a row with one face |
| Role `Narrator / Old Man at the Harbour / Additional Voices (voice)` | Second line under a headshot |
| No headshot; names such as `Zendaya`, `宮崎駿`, `Robert Downey Jr.` | Initials: one word, no spaces, a suffix |
| Studio `Metro-Goldwyn-Mayer Studios Inc. Television Distribution` | The value column in the facts panel |

## Numbers, time and size

| Value | Breaks |
| --- | --- |
| 0, 1, 2 | Zero states and plurals |
| 99 → 100, 999 → 1,000 | Badge width, thousands separator |
| Runtime 0, 45 s, 1 min, 11 h 30 min | "0 min", rounding, a wide label |
| Progress 0.4 %, 99.6 %, over 100 % | Invisible bar, "100 %" on something unfinished, a bar past its end |
| 512 KB, 943 MB, 1.2 TB; size unknown | Unit switch, "0 B of 0 B" |
| Download speed that changes every second | Text that jitters or resizes its row |
| Ends at 00:10, after midnight | "Ends at" for tomorrow |
| Airs in 40 min; in 11 months; no date | Every step of the relative time |
| Score 1, 10, 100, none | Three digits in a slot for one |

## Artwork

| Value | Breaks |
| --- | --- |
| No poster, no still, no backdrop | The placeholder, next to cards that have artwork |
| Poster that is 16:9 or square | Stretching, or a crop that hides the title |
| White or very bright backdrop | Text over it loses contrast |
| Nearly black poster | The card's edge vanishes into the background |
| Slow artwork | Cards jump, or stay blank, until it arrives |

## Lists

| Value | Breaks |
| --- | --- |
| 0 and 1 items | The empty state; a row or grid that looks broken with one card |
| One more than fits the row | Paging arrows, a card cut at the edge |
| 5,000 movies | Scrolling, memory, "Showing … of 5,000" |
| 25 libraries | The rail and any library menu |
| A library called `Kids' Movies & Cartoons (Dubbed, 4K Remux)` | Rail tooltip, menu width, page title |

## People, servers and services

| Value | Breaks |
| --- | --- |
| User name `J`; `bartholomew.fitzgerald@example.com` | Account rows |
| Server `https://jellyfin.media.home.example.org:8920/jellyfin` | Unbreakable string in Settings and in errors |
| 8 people in Watch Together, one with a 40-character name | The group pill and sheet |
| Audio track `Japanese - FLAC - 7.1 - Default (Commentary by the director and cast)` | Track menu width |
| 45 subtitle tracks | A menu taller than the window |

## States

| Value | Breaks |
| --- | --- |
| Loading | Placeholders that don't match the final layout |
| Error with a long server message | A panel that grows past its room, or raw error text |
| Offline with nothing downloaded | An empty Home |
| Every download state in one list | Status text of very different lengths |
| Every request state in one row | Same |
| Seerr, AniList or Simkl not connected | Gaps where their rows and buttons were |

Use `example.com`, `example.org` or `.test` for addresses, so the mock data never points at a real server.
