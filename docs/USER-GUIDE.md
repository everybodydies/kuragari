# Kuragari user guide

Only what the app doesn't show you by itself. In the desktop app, press `?` on
any screen for its keys, and `/` in Settings to search all settings.

**Install:** [Linux](#install-kuragari-on-linux) · [iPhone](#install-kuragari-on-an-iphone)<br>
**Connect:** [Simkl, AniList and MyAnimeList](#connect-simkl-anilist-or-myanimelist) · [Seerr](#connect-seerr) · [A server with its own certificate](#trust-a-server-with-its-own-certificate)<br>
**Fix:** [Wrong title tracked](#a-service-tracks-the-wrong-title) · [Skipping](#intros-or-credits-arent-skipped) · [Report a problem](#report-a-problem)<br>
**Do:** [Answer or delete a request](#answer-or-delete-a-request) · [Delete from the server](#delete-a-title-from-the-server)<br>
**More:** [Shaders](#use-shaders) · [Move your settings](#move-your-settings-to-another-computer)

## Install Kuragari on Linux

```sh
curl -fsSL https://raw.githubusercontent.com/everybodydies/kuragari/main/scripts/install-linux.sh | sh
```

You need a 64-bit PC with Ubuntu 22.04, Debian 12, Fedora 36 or newer.
Kuragari tells you when there is an update. By installing it you agree to its
[privacy policy](PRIVACY.md).

- **By hand:** get the AppImage from the
  [Releases page](https://github.com/everybodydies/kuragari/releases/latest),
  run `chmod +x kuragari-*.AppImage` and open it.
- **It can't find `fusermount`:** install the `fuse3` package.
- **It asks you to sign in after every restart:** install GNOME Keyring, KWallet
  or KeePassXC, which keep your sign-ins.
- **Remove it** (settings and downloads stay):

  ```sh
  curl -fsSL https://raw.githubusercontent.com/everybodydies/kuragari/main/scripts/install-linux.sh | sh -s -- --uninstall
  ```

## Install Kuragari on an iPhone

You need iOS 18 or later and [Feather](https://github.com/claration/Feather) with a
signing certificate of your own. By installing Kuragari you agree to its
[privacy policy](PRIVACY.md).

1. On the iPhone, open
   [Add to Feather](https://altdirect.app/?r=feather&url=https://raw.githubusercontent.com/everybodydies/kuragari/main/ios/source.json),
   or add this source in Feather by hand:
   ```
   https://raw.githubusercontent.com/everybodydies/kuragari/main/ios/source.json
   ```
2. Download Kuragari there, then sign and install it.

Install updates the same way over the old version, with the same certificate and
bundle identifier.

## Connect Simkl, AniList or MyAnimeList

Open Settings > Tracking, press **Connect** on the service's card and approve Kuragari
on the service's page.

**MyAnimeList** first asks for a client ID, which you get by creating a free app there
once. Simkl and AniList only need one if you choose **Use your own app**, should
Kuragari's ever stop working:

| Service | Fill in | Then copy |
|---|---|---|
| Simkl | Type: **TV, devices & command line** | The client ID, not the secret |
| AniList | Redirect URL: the address the card copied for you | The client's ID, a short number |
| MyAnimeList | App Type: **other**. App Redirect URL: the address the card copied for you | The client ID |

Any name works. Paste the ID into the card, press **Connect** and approve
Kuragari in the browser.

**AniList shows an error page after you approve:** copy that page's whole address.
On the card, press **Browser sign-in not working? Paste a token instead** and
paste it.

## Connect Seerr

In Seerr, copy the API key from Settings > General. In Kuragari, enter it with the
server's address in Settings > Seerr. Overseerr and Jellyseerr work too.

**Have the next season in time:** near the end of a season Kuragari asks whether to
request the next one. In Settings > Seerr, under **While you watch**, set it to
**Automatic** or **Off**, and pick how many episodes before the last.

## Trust a server with its own certificate

If your server uses https with a certificate that your device doesn't know, Kuragari
asks **Trust this server?** before it sends your password.

1. Compare the fingerprint with your server's. On the server, this prints it:

   ```sh
   openssl x509 -noout -sha256 -fingerprint -in certificate.pem
   ```

   For a `.pfx` file, which Jellyfin itself uses, get the `.pem` first:
   `openssl pkcs12 -nokeys -clcerts -in certificate.pfx -out certificate.pem`
2. If they are the same, press **Trust server**.

Kuragari then trusts only this certificate, and only for this server. When the server
gets another one, Kuragari stops connecting and asks again.

**It asks again and again:** some tools renew the certificate often. Caddy does so
about twice a day when it issues its own. Install the certificate of its authority on your
device instead, and Kuragari needs no question. In Caddy's data folder it is
`pki/authorities/local/root.crt`.

**Take it back:** open Settings > General in the desktop app, or Settings and your account on
the iPhone, and press **Stop trusting**. For Seerr it is in Settings > Seerr. Signing
out does it too.

## Answer or delete a request

1. Open the title. If the library has it, open the menu behind the sliders button (on
   the iPhone the **…** at the top) and press **Manage on Seerr**. Otherwise press
   **Request**, also once it says **Requested**.
2. Beside a request, press **Approve**, **Decline**, **Try again** or
   **Delete request**. You only see what your Seerr account may do.

Deleting a request leaves the files on the server.

## Delete a title from the server

This deletes the files for everyone who uses the server. Your Jellyfin account has to
be allowed to: an administrator sets that in Jellyfin, for each user.

1. Open the title, then the menu behind the sliders button (on the iPhone the **…**
   at the top), and press **Delete from server**. For one episode, use its own menu
   on the series' page.
2. For a series, pick the whole series or a season.
3. Read what is deleted, and type the name if you are asked for it. Clicking or
   tapping the name in the question copies it, so you can paste it. Then press
   **Delete**.

You have 10 seconds to press **Undo**. Closing the app doesn't stop it. Signing out does.

**It comes back:** Sonarr or Radarr downloaded it again. With Seerr connected and
allowed to manage requests, a whole movie or series leaves them too. For a season or
an episode, stop monitoring it in Sonarr first.

## A service tracks the wrong title

1. Open the title. For anime, pick the season that is wrong.
2. Open the menu behind the sliders button (on the iPhone the **…** at the top) and
   press **Fix match**, then search for the right title.
3. If a line about episode numbers shows, check the number. When one entry covers
   two seasons, season 2 may start at episode 13.
4. Press **Use this title**.

What was already sent stays on the service until you remove it there.

## What is that opening called?

1. Open the anime and pick the season, or play the episode.
2. Open the menu behind the sliders button on its page (on the iPhone the **…** at the
   top) or the settings menu in the player (on the iPhone its **…**).
3. Press **Songs**. In the player, those of the episode come first.
4. Press a song to search for it on Spotify. YouTube and copying the name are behind its
   **…**. An episode that plays pauses when Spotify or YouTube opens, except in a group.

To pick what a press does, use **Picking a song** in **Settings > Playback**.

To see it while you watch, turn on **Show songs while playing**, there or at the bottom
of Songs. During an opening or ending, a ♪ then stands beside the skip button:

- On the computer, point at it to see the name and click to find the song. `H` does the
  same, also after the ♪ has gone.
- On the iPhone, tap it to see the name and tap again to find the song.

The name also shows on the timeline where the song is heard. The ♪ needs an opening or
ending that is marked, like the skip button does.

The names come from AnimeThemes, which doesn't know every anime. Those of downloads are
saved with them, so they show without internet too.

## Intros or credits aren't skipped

Kuragari needs marks from your server (Jellyfin 10.10 or newer with a plugin that
finds intros) or chapters with names like "Intro" or "Ending". Without them, set
the part once and it works for the whole season:

1. While an episode plays, press `O` and pick **Parts to skip**.
2. Pick the part, then its chapter, or **Mark start and end**.

Choose between a button and automatic skipping in Settings > Playback, or for one
show on its page.

## Use shaders

Kuragari comes with none. Download shaders made for mpv (`.glsl` or `.hook`).

1. While a video plays, press `O` and open **Shaders**.
2. Press **Open shader folder** and copy the files into it.
3. Open **Shaders** again and pick the ones you want.

If the video stutters, turn some off.

## Move your settings to another computer

Export them in Settings > Advanced and import the file on the other computer, then
sign in there. Sign-ins, the download folder and the audio output aren't in the file.

Of your own mpv options, only those that change how videos look, sound or load come
along. Kuragari names the others, such as scripts and filters: add them again under
**mpv options** if you want them. [What is in the file](SETTINGS-FILE.md)

## Report a problem

- **Linux:** in Settings > Advanced, press **Open folder** at **Log** and send
  `kuragari.log` with what happened and when. If Kuragari doesn't start, the file
  is in `~/.local/share/kuragari/logs`.
- **iPhone:** tap **Share Log** in Settings > Help and About.

The log names titles, your server's address and folders, but never passwords.

## Coming from rfin

Kuragari is the new name of rfin. Quit rfin, then start Kuragari: it takes over
your settings, sign-ins and downloads.
