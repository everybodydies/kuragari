# Security

## Report a security problem

Please don't open a public issue for it, so that nobody can use the problem
before it's fixed. Instead,
[report it privately on GitHub](https://github.com/everybodydies/kuragari/security/advisories/new).
You need a GitHub account, and only you and the maintainer see the report.

Write down:

- the app (Linux or iPhone) and its version
- the steps that show the problem
- what someone could do with it

Leave out passwords and sign-in tokens, and check a log for private details
before you attach it.

Kuragari is made in spare time, so there is no promised response time. Fixes go
into the newest version only, so please check first that it still happens there.

## Get Kuragari safely

Only download it as the [README](../README.md#install) says. Files from other
places aren't checked by the maintainer.

Kuragari for Linux updates itself only to versions that the maintainer has signed.

## Connections without encryption

Both apps allow plain `http://`, because many Jellyfin servers at home have no
certificate. Outside your home network, Kuragari only signs in to Jellyfin or Seerr
that way if you type `http://` yourself.

## Certificates you trust yourself

A server can have a certificate that your device doesn't know. Kuragari then asks before it
sends anything. A yes is for that one certificate at that one server. All others are still
checked.
