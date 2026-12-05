# Plinko

Plinko is a project management tool built around adaptive scheduling: plans are scheduled together across a whole tenant, so people's time is shared sensibly between every plan they work on, and the schedule follows every change as it is made, live for everyone viewing.

## Usage

### Debug

`./run_debug.sh` builds the debug client and server and runs a tenant on http://127.0.0.1:3000, logging in as `admin@example.com` with `change-me-now`. Its files are in `data/Debug`.

### Release

```
deploy/build.sh
sudo deploy/install.sh
sudo deploy/new_tenant.sh <name> <port> <admin email>
```

builds it, installs it under `/opt/plinko`, and runs a systemd service for the tenant, with its files in `/opt/plinko/data/<name>`. Put a proxy in front of the port.

## Docs

- `docs/development.md` running the debug build, the settings, and the checks.
- `docs/release.md` building, installing, backing up and running tenants in production.
- `docs/layout.md` the folders, the source layout of the `plinko` crate, and its conventions.
- `docs/scheduler.md` the scheduler's spec, how it decides, and how it is built and measured.
- `docs/client.md` the client and server stack, how updates sync, storage, auth, and what is left.
- `docs/requirements.md` the decisions for requirements management, which is not built yet.
- `docs/agents.md` how AI agents work in a tenant: tokens and an MCP server over one catalogue of operations.
- `docs/plinko1-ui.md` how the first version's web client looked and behaved: theme, layout, the Gantt, and the other views.

## Legacy

This is the second version of the plinko project, the original repository is still available under [plinko-legacy](https://github.com/oranellis/plinko-legacy)

## Development ToDo's

- [x] Add groups to plans for automatic user plan enrollment
- [x] Keybinds on all pages (entirely keyboard interaction)
- [x] Organisation default calendar, plan default override, per task affinity chain
- [x] Allow workers to be swapped between individuals, collections, and placeholders
- [x] Shared milestones between plans
- [x] A worker chosen by group or tag can ask for one person or for everyone in the plan who matches, toggled in its collection window
