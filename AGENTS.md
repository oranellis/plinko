# Notes for agents

## Client: track a memo before any memo made from it

`reactive_graph` 0.2 (Leptos 0.8) can lose a change when an effect, or a reactive closure in a
`view!`, depends on a memo `M` directly and also on a memo `N` that reads `M`, and checks `N`
first. Checking `N` brings `M` up to date while the effect is the current observer, and a memo
that changes does not mark the current observer dirty. If `N` comes out the same, the effect then
finds `M` already up to date and skips its run. The change shows only once something else wakes
the effect.

An effect's sources are checked in the order it first read them, so the fix is the order of the
reads:

```rust
// wrong: `linked` reads `staged`, so a change to `staged` alone is lost
let _ = (linked.track(), staged.track());
// right
let _ = (staged.track(), linked.track());
```

- Only memos are affected. A signal that is set marks everything that reads it, so a signal can be
  read in any order.
- A `Signal::derive` is not a node of its own. Reading one reads whatever it reads, so look
  through it: the Gantt's `selected` is `chosen`, a memo made from `scene`.
- A memo reading other memos is fine on its own: a memo checks again whether it was marked dirty
  while it checked its sources, but an effect does not.
- The order can also break silently: a refactor that reads `N` first in a closure that reads `M`
  later brings the bug back.

Where it has bitten: the Gantt's draw effect (`client/src/gantt/mod.rs`) tracked `linked` before
`staged`, so moving a date constraint with the keys did not redraw the chart until the pointer
moved. Each place that depends on this order has a comment pointing here.

## Client: giving a page its keys

- A page's keys are a `keyscope::Table`, given to `keyscope::listen_page`, which acts for the
  scope it is made in: the page, or the window it is inside.
- A row made with `keyscope::marked` presses whatever visible control has `data-key` set to its
  key, so a form-like page needs no context of its own.
- Every key shows where it works: a letter of a button's label through `KeyLabel`, or else a
  `KeyBadge` that shows while ctrl is held. A badge names a key of a table, and a debug build
  asserts the table has it, so the end-to-end run catches a badge that lies.
- Add the table to `PAGES` in `client/src/help.rs`. Its test fails if a table gives one key two
  rows.
- h j k l go with the arrows wherever the page has no other use for them; `ui::arrows_between`
  only sees them once the page's table has passed them over.
- `keyscope::provide` sets the scope for everything later made in the same owner, not only the
  component that calls it, as a component makes no owner of its own. A menu or a part of a page
  passes its scope to its own `KeyLabel`s and `KeyBadge`s instead; only something drawn in an
  owner of its own, such as a window or an overlay inside a `<Show>`, provides it.
- Test key changes in Firefox as well as Chromium: Firefox sends no `focusout` when a text box
  with focus is removed, which once left every letter unlit after the plan switcher closed.

## Versions

The version is set once, under `[workspace.package]` in the root `Cargo.toml`, and only changes
when the user makes a release. Ordinary commits leave it, whatever they change. A release is its
own commit, made when something is worth deploying, see `docs/release.md`. Before 1.0 a release
is numbered against the one before it:

- If anything in it breaks compatibility, it bumps the minor version (0.3.2 to 0.4.0). That is
  stored data an older build cannot read, or a tool, resource or argument of the MCP server that
  changes or goes away. The client and the server always ship together, so a change to the
  protocol between them does not count.
- Otherwise it bumps the patch version (0.3.2 to 0.3.3).

Never make a release, add or delete a git tag, or move the `release` branch without the user's
permission.
