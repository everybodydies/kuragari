# Kuragari logo: usage

**Name:** kuragari (暗がり), Japanese for a dark place.

**Idea:** a jellyfish swimming right is a play button. Three tentacles: Jellyfin, AniList, Simkl.

## Which file

| Where | File |
|---|---|
| README header, website | `kuragari-horizontal-on-light`, `-on-dark` |
| Narrow or square spaces | `kuragari-stacked-on-light`, `-on-dark` |
| Name only | `kuragari-wordmark-on-light`, `-on-dark` |
| GitHub social preview | `kuragari-social-preview.png` (1280 x 640) |
| Symbol, dark backgrounds | `kuragari-symbol-on-dark` |
| Symbol, light backgrounds | `kuragari-symbol-on-light` |
| One colour only | `kuragari-symbol-black`, `-white`, `-violet` |
| Desktop or store icon | `kuragari-app-icon.svg`, `app-icon-*.png` |
| Windows executable | `app-icon.ico` |
| Platforms that round corners themselves | `kuragari-app-icon-square.svg` |
| Browser tab, tray, anything 48 px or smaller | `kuragari-favicon.svg`, `favicon.ico`, `favicon-*.png` |
| iOS home screen | `apple-touch-icon.png` |

## Colours

| Name | HEX | RGB |
|---|---|---|
| Main violet (body) | `#6152DF` | 97, 82, 223 |
| Light violet (tentacles on dark) | `#9F92FF` | 159, 146, 255 |
| Near-black (background, name on light) | `#070707` | 7, 7, 7 |
| Icon tile | `#141414` | 20, 20, 20 |
| White (name on dark) | `#FFFFFF` | 255, 255, 255 |

## Rules

- Keep clear space on every side of at least two tentacle widths (about 1/5 of the symbol's width).
- Use the wavy version above 48 px and the straight-tentacle favicon at 48 px or smaller.
- Light violet tentacles are for dark backgrounds only.
- Write the name in lowercase inside the logo and as "Kuragari" in text.
- The name is drawn as shapes, so no font is needed. Don't retype it in one.
- Always point it right. Don't rotate, mirror, stretch, or add gradients or shadows.

## README snippet

```html
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/kuragari-horizontal-on-dark.svg">
  <img src="assets/kuragari-horizontal-on-light.svg" width="420" alt="Kuragari">
</picture>
```

## Web snippet

```html
<link rel="icon" href="/favicon.ico" sizes="16x16 32x32 48x48">
<link rel="icon" href="/kuragari-favicon.svg" type="image/svg+xml">
<link rel="apple-touch-icon" href="/apple-touch-icon.png">
```
