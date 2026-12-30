# Licenses of the skills

The skills and agents in `.claude/` come from other projects and keep their
own licenses. Only `bug-hunt`, `consistency-check` and `release-check` were made here and have
the license of Kuragari. They help with working on Kuragari and are not part of the app.
Each adapted skill has its own `LICENSE` file and names its source at the top
of its `SKILL.md`.

| Skill | Source | License |
|---|---|---|
| `break-ui`, `interrupt-ui`, `rust-testing`, `diagnosing-bugs` | named in each `SKILL.md` | MIT, see each `LICENSE` |
| `swiftui-expert-skill` | [AvdLee/SwiftUI-Agent-Skill](https://github.com/AvdLee/SwiftUI-Agent-Skill), Copyright (c) 2026 Antoine van der Lee | MIT, below |
| `axiom-design`, `axiom-testing` and the agents `liquid-glass-auditor`, `swiftui-performance-analyzer`, `concurrency-auditor`, `energy-auditor`, `accessibility-auditor` | [CharlesWiltgen/Axiom](https://github.com/CharlesWiltgen/Axiom), Copyright (c) 2025 Charles Wiltgen | MIT, below |
| `improve-codebase-architecture`, `codebase-design`, `domain-modeling`, `grilling` | [mattpocock/skills](https://github.com/mattpocock/skills), Copyright (c) 2026 Matt Pocock | MIT, below |
| `impeccable` and the `impeccable-*` agents | [pbakaus/impeccable](https://github.com/pbakaus/impeccable), Copyright 2025 Paul Bakaus | Apache-2.0, text in `THIRD-PARTY-LICENSES.txt` |

Impeccable's notice says that its `reference/ios.md` and `reference/android.md`
are distilled from [platform-design-skills](https://github.com/ehmo/platform-design-skills)
by ehmo, under the MIT license.

## MIT license

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
