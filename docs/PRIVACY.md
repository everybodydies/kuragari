# Privacy policy

This is for both apps, on Linux and on the iPhone. Kuragari has no accounts, ads or
usage statistics of its own, and no server. Whoever makes it gets none of your data:
it stays on your device and goes only to the services below.

## Who gets what

- **Your Jellyfin server:** your sign-in, the name of your device and the version of
  Kuragari, your searches, what you play and how far you got, what you mark as
  watched or as a favourite, and what you delete from it. When you watch together,
  the others in the group see your user name there.
- **Simkl, AniList and MyAnimeList, if you connect them:** what you watched, your
  searches, and the ratings and list changes you make. Kuragari reads your lists and
  your user name there. You sign in on their own pages, so it never sees those
  passwords. In Settings > Tracking you choose which libraries they hear about.
- **Your Seerr server, if you connect it:** its API key, your searches and requests,
  and what you delete from the server.

Kuragari also asks these for data. Like any website, they see your IP address:

- GitHub, for the lists that match anime to AniList
- on Linux, GitHub once a day and when you press Check now, for the number
  of the newest version (you can turn the daily look off under Settings > General)
- with only MyAnimeList connected, AniList, for airing times, Discover, searches and
  which anime is which. AniList then sees which anime are asked for, what you search
  for and the filters you pick, but not your MyAnimeList name.
- AnimeThemes, for the names of openings and endings, when you open Songs. With "Show
  songs while playing" on (Settings > Playback, off at first), also for the anime you
  watch or have downloaded. It then sees which anime are asked for.
- TMDB, AniList, MyAnimeList and Simkl, for some posters (Simkl's through the image
  service wsrv.nl)

Trailers on other sites, searches for a song and links to a title's page open only when
you choose them. Those sites then see your visit like any other.

Each service handles what it gets by its own privacy policy:
[Simkl](https://simkl.com/about/policies/privacy/), [AniList](https://anilist.co/terms),
[MyAnimeList](https://myanimelist.net/about/privacy_policy),
[TMDB](https://www.themoviedb.org/privacy-policy),
[GitHub](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement).
Nothing is sold or passed on to anyone else.

## What stays on your device

- Settings, downloads, pictures, and copies of your lists, so that they show at once
- Sign-ins, in the system's keychain
- A log of what went wrong. It can name your server and what you watched, but holds
  no passwords. Nobody gets it unless you send it.

## Delete it

- **Disconnect** a service in Settings > Tracking: Kuragari deletes its sign-in and
  the copy of your lists. The daily backup of its data and its notes for automatic
  downloads can keep parts of them for longer. Your account and lists at the service
  stay as they are.
- **Everything on Linux:** disconnect the services and sign out of Jellyfin,
  [remove Kuragari](USER-GUIDE.md#install-kuragari-on-linux), then delete
  `~/.local/share/kuragari`, `~/.cache/kuragari` and your downloads.
- **Everything on the iPhone:** disconnect the services and sign out of Jellyfin,
  then delete the app. The order matters: iOS can keep sign-ins of a deleted app.

## Questions and changes

Ask, or report misuse of Kuragari, in an
[issue on GitHub](https://github.com/everybodydies/kuragari/issues). Issues are
public, so leave out private details. When this policy changes, the new text is
here, and [its history](https://github.com/everybodydies/kuragari/commits/main/docs/PRIVACY.md)
shows what changed.
