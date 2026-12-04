# Development

## Running it

`./run_debug.sh` builds the debug client (`client/build.sh`) and server, and runs them. Open
http://127.0.0.1:3000 and log in as `admin@example.com` with `change-me-now`. The tenant is named
`Debug`, so its database is `data/Debug/tenant.db` in the repo, and the admin login is only used
when that folder is empty. Delete `data/Debug` to start again.

After a client change run the script again, or just `./client/build.sh` and refresh, since the
server reads the client's files from disk on each request. Needs the `wasm32-unknown-unknown`
target and `wasm-bindgen-cli`.

Both are stamped with `git describe` when built, and the server closes the socket of a client of
another build, which reloads once and then says it is out of date. So after a commit, a new tag,
or a change staged, build both again, not only the client. `PLINKO_BUILD` in the environment
sets the stamp instead, for a build outside git.

`cargo build` makes the server only: `client/dist` comes from `client/build.sh`.

## The Rover example

`PLINKO_TENANT=Rover PLINKO_EXAMPLE=1 ./run_debug.sh` makes a tenant with every part of the app in
use, to try it out or show it: people in groups with tags, a spec of three levels with groups,
links, blocks and owners, a lifecycle of reviews with two done (baselines, a lock, decided and
rejected changes) and CDR under way with changes kept on it, and two plans whose milestones are
tied to the reviews and share one between them. It is made as the updates a team would have made
over the six weeks up to today, so its history is real. The admin logs in as usual, and everyone
else as `<first name>@rover.example` (`ada`, `ben`, `chiara`, `dev`, `elena`, `farid`) with the
admin's password, to see it as they do. The code is `server/src/example.rs`. Delete `data/Rover`
to make it again as of today.

## Settings

The server reads the environment, and `run_debug.sh` passes these on if they are set.

- `PLINKO_TENANT` the tenant's name, always needed. Its files are in `data/<name>` under the folder
  the server runs from. A name is letters, digits, `-` and `_`.
- `PLINKO_ADMIN_EMAIL`, `PLINKO_ADMIN_PASSWORD` the first admin, read only when the tenant is made.
- `PLINKO_EXAMPLE=1` makes a new tenant as the Rover example instead of empty (see below). Read
  only when the tenant is made.
- `PLINKO_LISTEN` the address, default `0.0.0.0:3000` so every interface (set it to `127.0.0.1:3000` to keep it to this machine, or if the port is taken).
- `PLINKO_FILES` the client build, default `client/dist` under where it runs.
- `PLINKO_INSECURE_COOKIES=1` lets the session cookie go over plain HTTP. Never set it when hosting.

## Checks

- `./check.sh` formatting, clippy (warnings fail it), all tests, and builds the model and client for the browser.
- `client/e2e/run.sh` browser checks against a throwaway tenant (needs node and chromium, set
  `CHROMIUM` if it is not on the PATH).
- `PLINKO_BENCH_SAVE=1 cargo run --release -p plinko --example bench` times scheduling 1000 tasks
  and saves that tenant as `data/Bench`. Run it with `PLINKO_TENANT=Bench` and log in as
  `root@localhost` with `password123` to try the client on a lot of work.
- `client/e2e/perf.sh [--release]` times hovering, panning, zooming and scrolling the chart, the list,
  allocations and the availability calendar on the `data/Bench` tenant (made as above), as the main
  thread's busy time per step and frame times. `PROFILE="gantt hover"` also lists where the script
  time went. Dev builds optimise dependencies and the client (see the root `Cargo.toml`), since
  unoptimised wasm made the chart lag.
- `cargo run --release -p plinko --example score [seeds] [plans]` scores how well the scheduler keeps
  hard dates on made up plans of 500 tasks with a tenth dated (misses, days late, plan end). Use it
  when changing how work is ordered. On 20 seeds of one plan the repair rounds took misses from
  3.0 to 0.8 and days late from 19 to 4.7, at about 0.65 s to schedule instead of 0.3 s.
- `INCREMENTAL=n` with `rich` makes n small edits, timing each incremental update against a full run.
- `cargo run --release -p plinko --example rich [seeds] [plans] [tasks per plan] [people]` makes larger
  tenants (part time people and Friday half days, task affinities, tags and user groups, dates on a
  tenth of the tasks) and scores the scheduler on them. `EXPORT=dir` writes them as JSON,
  `examples/cpsat.py` solves that with CP-SAT (`pip install ortools`) and writes the solver's
  schedule, and `VALIDATE=dir` checks the real scheduler accepts it, every task on the solver's day
  with the solver's person. On the seeds tried CP-SAT keeps all dates where the scheduler misses a
  few and finishes a few percent sooner, see `docs/scheduler.md`.

