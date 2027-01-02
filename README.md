<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/kuragari-horizontal-on-dark.svg">
    <img src="assets/logo/kuragari-horizontal-on-light.svg" width="420" alt="Kuragari">
  </picture>
</h1>

<p align="center">
  A native Jellyfin app for Linux and iPhone, made with Rust.
</p>

> ⚠️ **Heads up: Kuragari is a passion project, and it's heavily vibe-coded.**
>
> The ideas and the design are mine. I decide how Kuragari looks, how it moves and how
> it reacts, on the desktop as well as on the iPhone. The code behind it was mostly
> written by Claude, so you may run into a bug or a rough edge here and there.

<table>
  <tr>
    <td><img src="docs/images/desktop-home.jpg" alt="Home on Linux: a banner, titles to continue and favourites"></td>
    <td><img src="docs/images/desktop-title.jpg" alt="A series on Linux, with its list status, ratings and episodes"></td>
  </tr>
  <tr>
    <td><img src="docs/images/desktop-player.jpg" alt="The player on Linux, with chapters and Skip intro"></td>
    <td><img src="docs/images/desktop-lists.jpg" alt="Lists on Linux: what you plan to watch, from all your services"></td>
  </tr>
</table>

<table align="center">
  <tr>
    <td><img src="docs/images/iphone-home.jpg" width="190" alt="Home on the iPhone"></td>
    <td><img src="docs/images/iphone-title.jpg" width="190" alt="A series on the iPhone, with its ratings and episodes"></td>
    <td><img src="docs/images/iphone-lists.jpg" width="190" alt="Lists on the iPhone"></td>
  </tr>
  <tr>
    <td colspan="3"><img src="docs/images/iphone-player.jpg" width="622" alt="The player on the iPhone, with Up Next, Chapters and Skip Parts"></td>
  </tr>
</table>

## Features

- **Your anime lists, built in.** AniList, MyAnimeList and Simkl in one place.
  Finish an episode, and they update by themselves.
- **Skipping you control.** Intros, recaps, credits and previews. If a series has
  none marked, set them yourself.
- **Missing something?** Request it through Seerr without leaving the app, down to
  the season.
- **Great offline.** Download episodes, or let the next ones arrive by themselves.
  What you watched is sent once you are back online.
- **A real app, not a website in a window.** Built for Linux and for iPhone, with
  [mpv](https://mpv.io) inside, free and open source.

Also: a calendar of what airs next, new anime by season, and watching together
with friends. [All features](docs/FEATURES.md) · [User guide](docs/USER-GUIDE.md)

## Still a beta

Kuragari works, but few people have used it yet. This is how it's checked:

- **Tests:** about 2,500 automatic tests, which have to pass before each release.
- **AI reviews:** Claude checks each code change before it goes in. OpenAI's Codex
  looks at many of the risky ones as well.
- **Me:** I try the apps on my own Linux PC and iPhone. No person has read all of
  the code.
- **Not tested yet:** iPhones with iOS 18 to 26, and other people's servers and
  libraries.

Something doesn't work? [Tell me](docs/CONTRIBUTING.md#report-a-bug).

## Install

By installing Kuragari you agree to its [privacy policy](docs/PRIVACY.md). In short:
it collects nothing about you.

**Linux** ([requirements](docs/USER-GUIDE.md#install-kuragari-on-linux))

```sh
curl -fsSL https://raw.githubusercontent.com/everybodydies/kuragari/main/scripts/install-linux.sh | sh
```

Don't want to run a script? Download the AppImage from the
[Releases page](https://github.com/everybodydies/kuragari/releases/latest) and
[start it by hand](docs/USER-GUIDE.md#install-kuragari-on-linux).

**iPhone:** get [Feather](https://github.com/claration/Feather), then
[add Kuragari to it](https://altdirect.app/?r=feather&url=https://raw.githubusercontent.com/everybodydies/kuragari/main/ios/source.json)
([steps](docs/USER-GUIDE.md#install-kuragari-on-an-iphone)).

## Credits

Made with [Slint](https://slint.dev), [mpv](https://mpv.io),
[TMDB](https://www.themoviedb.org), [AniList](https://anilist.co),
[MyAnimeList](https://myanimelist.net) and [Simkl](https://simkl.com). The films in
the pictures are open movies by the [Blender Foundation](https://studio.blender.org/films/);
their scores and list entries are examples. [All credits](docs/CREDITS.md)

## License

Kuragari is free software under the [GPL, version 3 or later](LICENSE). It isn't
made or endorsed by Jellyfin or any of these services. Kuragari doesn't come with or
host any films or series. It plays what's on your own Jellyfin server.

The license covers the code, not the Kuragari name and logo. Unchanged copies and
packages may use them; a changed version you share needs its own name and logo.

[Privacy](docs/PRIVACY.md) · [Build it yourself](docs/DEVELOPMENT.md) · [Contribute](docs/CONTRIBUTING.md)
