---
name: rust-testing
description: How to test Kuragari's Rust code - unit tests, wiremock API tests, async and time, the SQLite store, and property-based tests with proptest for parsing, matching and file names. Use when adding or changing Rust logic, fixing a bug that needs a regression test, or judging whether tests are good enough.
metadata:
  source: https://github.com/affaan-m/ECC (skills/rust-testing, commit c127cca), adapted to this repo
  license: MIT, see LICENSE
---

# Rust testing

Tests here should fail when Kuragari would misbehave for the person using it, and at no other time.

## Order of work

1. **Name the behaviour** in one sentence: "a special never raises AniList progress". That is the test's name.
2. **Write the test and watch it fail** for the expected reason. A test you have never seen fail proves nothing. For code that already works, put one mistake at a time into it, the ones somebody could really make: the sign turned round, the limit off by one, the wrong one of two values, the guard gone. Each has to turn a test red. One that stays green names the test that is missing. Then restore the code.
3. **Write the least code** that passes.
4. **Clean up** with the tests green.

For a bug, the failing test comes from the `diagnosing-bugs` loop.

## Which kind of test

| What changed | Test | Where |
| --- | --- | --- |
| A pure function: labels, sorting, filters, download rules | Unit test | `#[cfg(test)] mod tests` in the same file |
| A request or response for Jellyfin, Seerr, Simkl, AniList | `wiremock` | `crates/<crate>/tests/*.rs` |
| Anime matching | Small hand-written lists, then properties | `crates/animemap/tests/fixtures.rs` |
| Settings, cache, tracker queue | `Store::open_in_memory()`; `tempfile` for reopening or two connections | `crates/store` |
| Anything that parses, maps, cleans or round-trips input | Property test as well | Next to its unit tests |
| How a screen looks or moves | Not a Rust test: `ui-preview`, `break-ui`, `interrupt-ui` | |

If logic can only be tested through the window, move the decision into a plain function that takes values and returns values, and test that. Don't build a mock of the window, and don't add `mockall` or a trait that exists only for a test: the API clients take a base URL, so `wiremock` tests the real code.

## Unit tests

- A table with a message per row is enough; `rstest` isn't needed.
- `assert_eq!` over `assert!(a == b)`: it prints both sides.
- Compare against a value you wrote down, not one computed the same way as the code. Pick values where a wrong rule gives another answer: if the smallest is also the first, the test can't tell which one the code took.
- For errors, match the variant: `assert!(matches!(err, Error::Unauthorized))`. Test `is_transient()` (jellyfin) or `is_retryable()` (trackers) where a retry depends on it.
- Cover the edges the services really produce: missing field, `null`, empty string, unknown enum value, 0, negative, NaN.

## API tests with wiremock

```rust
#[tokio::test]
async fn server_error_is_retried_later() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/sync/history"))
        .respond_with(ResponseTemplate::new(503))
        .expect(1)
        .mount(&server)
        .await;

    let err = client(&server).add_to_history(&item()).await.unwrap_err();
    assert!(err.is_retryable(), "{err}");
}
```

(The client call stands for the crate's own; copy the setup helper at the top of that crate's test file.)

- Take response bodies from the public API docs or a real server's answer with secrets removed, and say which in a comment.
- Assert the request too (`body_json`, `header`, `query_param`, `.expect(n)`): sending the wrong progress is worse than failing to read a reply.
- Test 401, 404, 429 with `Retry-After`, 5xx, and a body that isn't JSON where the caller treats them differently.
- Never call a real service from a normal test. Tests that need one skip themselves without their variable (`JELLYFIN_TEST_URL`) or are `#[ignore]`d with the reason.

## Async and time

- Never `sleep` to wait for something. Await the result, a channel, or a condition with a `tokio::time::timeout` around it.
- Pass "now" into the function instead of reading the clock inside it. The queue's `due(now, limit)` is the model.
- The time of day can jump: a corrected clock, a computer waking up. Measure how long something took with `Instant`, and give code that compares times of day a test in which the clock moves.
- For code that must use tokio timers, `#[tokio::test(start_paused = true)]` needs tokio's `test-util` feature in that crate's dev-dependencies. Don't combine it with `wiremock`: real sockets and a paused clock make timeouts fire early.
- For stale-result bugs, finish the calls in the wrong order on purpose and check that the newest one wins.

## Property tests with proptest

An example test checks the inputs you thought of. A property test checks a rule against hundreds of inputs you didn't. Use it for parsing, matching, file names, sorting, and anything with an inverse.

`crates/core` has `proptest` already. The first property test in another crate adds it to that crate's `[dev-dependencies]` (`proptest = "1"`) and updates `Cargo.lock`.

For things that can happen in any order (a download paused, deleted and watched while its task runs), let proptest make the list of steps and check the rules after each one. `crates/core/src/downloads/clash_tests.rs` does this, with each order that once broke something as a named test.

Rules worth stating here:

| Code | Property |
| --- | --- |
| Any parser of server or list data | Never panics, whatever the bytes |
| `sanitize`, download paths | No separators or control characters, no trailing dot or space, short enough in **bytes**, never empty, and cleaning twice changes nothing |
| Anime matching | The episode is at least 1; unknown shows give `None`; without explicit mappings, two episodes of one season never give the same result. (With them they may: `;2-6+7;` puts two TVDB episodes on one AniDB episode.) |
| Tracker progress | Never goes down |
| Filter and sort | Same items in and out, and sorting twice changes nothing |
| Settings and queue payloads | What is saved loads back equal |

```rust
use proptest::prelude::*;

proptest! {
    #[test]
    fn cleaning_a_name_twice_changes_nothing(name in "\\PC{0,200}") {
        let once = sanitize(&name);
        prop_assert_eq!(sanitize(&once), once);
    }
}
```

- `"\\PC{0,200}"` is any printable text, which includes CJK and emoji; `any::<String>()` adds control characters.
- Don't copy the implementation into the test. If the only property you can state is "does the same as the code", write examples instead.
- Build valid input with a strategy (`prop_map`) rather than rejecting most of it with `prop_assume!`.
- When one fails, proptest prints the smallest input. Add it as a named unit test, and commit the `proptest-regressions` file.
- Keep a property test under about a second.

## Running

```bash
cargo test -p <crate> <part of a name>       # while working
cargo test -p <crate>                        # the crate you changed
cargo test -p kuragari --bin kuragari        # the app's own tests (needs libmpv to link)
cargo test --workspace --exclude kuragari    # all library crates
```

Run the app's tests and `ui-preview`'s one after the other: each takes about 6 GB to compile. After a failure, run only what failed until it passes.

Don't add CI jobs or start a GitHub build for tests; builds run only when the person asks.

Coverage (`cargo llvm-cov`, if installed) is for finding code nobody tested. There is no percentage to reach.

## Before you call it done

- [ ] Each new test has been seen to fail
- [ ] A person's wrong result, not only a crash, would turn a test red
- [ ] Error paths and empty input are covered where the code has them
- [ ] No sleeps, no real services, no order between tests, no shared files
- [ ] No test was weakened, ignored or deleted to get to green
- [ ] A bug that the tests brought up is reported or fixed, not written into a test as if it were right
