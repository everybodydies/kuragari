# Contributing to Kuragari

Bug reports, ideas and code are welcome. The maintainer decides what goes in.

## Report a bug

[Fill in the bug form](https://github.com/everybodydies/kuragari/issues/new?template=bug.yml)
with:

- the app (Linux or iPhone) and its version
- the steps that lead to it, what happened and what you expected
- the log: [where to find it](USER-GUIDE.md#report-a-problem). It names
  titles, folders and your server's address, so remove what you don't want
  public.

Found a security problem? Don't open an issue, [report it privately](SECURITY.md).

## Send a change

- **Ask first if it's big.** Open an issue before you build a new feature or
  redesign something. Small fixes can come straight as a pull request.
- **One change per pull request**, with a screenshot if it changes how
  something looks.
- **Say what you tested, and on what**, such as "Fedora 43" or "iPhone 15,
  iOS 26".
- **Think of the other app.** Kuragari is a Linux and an iPhone app. Check
  whether your change fits both, and say so if you only did one.
  [BOTH-APPS.md](BOTH-APPS.md) lists what each app has.
- **Add a line to [CHANGELOG.md](../CHANGELOG.md)** if users will notice the change.
  [How to write it](DEVELOPMENT.md#versions-and-change-notes)
- **Start the title with what kind of change it is**, such as
  `fix(ios): keep the volume after a call` or `feat: hide titles from Home`. That's
  [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/). Not sure?
  Send it anyway, the title can be fixed when it's merged.

[DEVELOPMENT.md](DEVELOPMENT.md) explains how to build and test the apps, and
[ARCHITECTURE.md](ARCHITECTURE.md) how the code fits together.

## AI help

AI help is fine, and most of Kuragari is written with it. Say so in the pull
request. You have to understand what you send and have tested it yourself. Coding
agents follow [AGENTS.md](../AGENTS.md).

## Licence

Your code goes in under the same licence as the app, the
[GPL, version 3 or later](../LICENSE). You also allow the maintainer to offer it
under other terms, such as on Apple's App Store. Only send code that you may share
that way.
