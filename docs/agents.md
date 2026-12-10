# Agents

Decisions for letting AI agents work in a tenant directly, instead of through the web page: an MCP
server at `/mcp`, signed in with a token, over one catalogue of operations. A plain HTTP API waits
until something other than an agent needs one.

Built so far: tokens, made, listed and revoked in Preferences, which act as their user, reading only
or changing things; and `/mcp` with reads that outline a plan or a spec by name, tools the size of a
task that take names, and `apply_update` for anything else, each with dry runs. Every update in the
log, and every entry of a spec's history, says what made it (`via`): a person, an agent by its
token's id and name, or the server itself.

## Connecting an agent

Make a token in Preferences, under Tokens for Agents. It is shown once, with the command that adds
it to Claude Code:

```
claude mcp add --transport http plinko https://plinko.example.com/mcp \
    --header "Authorization: Bearer plinko_…"
```

Other hosts take the same URL and header. A token that only reads can still try any change as a
dry run.

## How an MCP server works

The Model Context Protocol is how an agent's host, such as Claude Code, Claude Desktop or an IDE,
finds out what an outside system can do and does it. The host runs the model; the MCP server is the
system's side. They speak JSON-RPC 2.0.

- **Transport.** A local server is a process the host starts, spoken to on its stdin and stdout. A
  remote one, which Plinko's would be, is one HTTP endpoint, Streamable HTTP: the host POSTs each
  JSON-RPC message, and the server answers with JSON, or with a stream of server-sent events when it
  has more than one thing to say.
- **Starting.** The host sends `initialize`, saying which version of the protocol it speaks and what
  it can do. The server answers with its name and version, what it offers (tools, resources,
  prompts), and `instructions`: free text that hosts put into the model's context, as a short guide
  to using the server. The host then sends `initialized`, and the session is open.
- **Tools** are what the model can do. `tools/list` gives each tool's name, a description written for
  the model, a JSON Schema of its input, optionally a schema of its output, and hints such as
  read only, destructive or idempotent, which hosts use to decide what to ask the person before
  running. The host puts the list into the model's context at once, so the model knows the tools
  without asking. `tools/call` runs one: the result is content for the model to read, text, and
  optionally `structuredContent` matching the output schema. A tool that fails returns a result with
  `isError` set and says why, so the model sees the reason and can try again; a JSON-RPC error is for
  a broken request, such as an unknown tool.
- **Resources** are what the model can read, each at a URI, such as `plinko://spec/S4uI8J8F`.
  `resources/list` and `resources/read` give them, and templates such as `plinko://spec/{id}` cover
  many. A host can subscribe to one and be told when it changes. Hosts differ in how much they use
  resources: many show them for the person to attach rather than letting the model read them itself,
  so anything the model must be able to reach should be a tool too.
- **Prompts** are ready made requests the person can pick, such as "review this spec before its
  PDR". They are optional.
- **Signing in.** A remote server may ask for OAuth 2.1, the host doing the sign in in a browser, or
  take a bearer token the person puts in the host's settings. Most hosts support the token.
- **Changes.** The server can tell the host its list of tools or resources changed, and the host
  fetches it again.

So, for a model in a host connected to Plinko: on connecting it has the instructions and every
tool's name, description and input in its context; it reads what it needs by tools; it acts by
tools, each checked by the server exactly as the web page's updates are; and an error tells it what
to change.

## The connection

- Agents have a route of their own, `/mcp`. It takes only a bearer token,
  `Authorization: Bearer <token>`, and refuses the session cookie; the web page's routes and its
  socket refuse tokens. A token taken from an agent cannot drive a browser, and a browser's session
  cannot drive an agent.
- Everything an agent does goes through the same path as the web page's updates: the same checks of
  rights and rules, the same update log, the same spec history, and it shows live to everyone
  watching. Nothing is possible through MCP that is not possible on the page.

## Tokens

- **Long lived.** Made by a user in their preferences, each with a name, an optional expiry and a
  scope: read only or read and write, and either everything the user can see or only some plans and
  specs. It is shown once, and stored as a hash, as sessions are. It acts as its user and never
  beyond them: a token's rights are its user's rights cut down by its scope.
- **Short lived.** A long lived token can be traded for one that lasts an hour, with the same scope
  or less, so an agent need not send the long lived one with every request. Later, the OAuth sign in
  MCP describes gives short lived tokens to hosts that support it, with no token to copy.
- A user sees their tokens, when each was last used, and revokes any at once. An admin sees and
  revokes every token in the tenant.
- Every change records the token with its user: each update in the log and each entry of a spec's
  history has `via`, `Person`, `Agent { token, name }` with the token's name as it was, or `Server`,
  so what an agent did can be picked out. Nothing shows it yet; the history page could say "Admin,
  by the token Release agent" and filter on it.

## The catalogue

One list of operations, each with its name, a description written for a model, the JSON Schema of
its input, the rights it needs, and whether it changes anything. The MCP tools are made from it, so
`tools/list` is the help: it reaches the model when it connects, with nothing to call. It holds no
logic of its own beyond turning names into ids; every operation is an update or a read the server
already does.

- Reads: an overview of what the token sees (plans, specs and people, with ids and names), a plan,
  a spec, and their items, each as the token's user may see it, the same view the web page's socket
  sends.
- `apply_update`: any update, as the web page sends it, a `TenantUpdateType`, in JSON. Every update
  the server takes is possible through it.
- Every operation that changes something takes `dry_run`: checked and applied to a copy, nothing
  committed, and it says what would happen.
- The internal types do not all go to JSON as they are: some maps have keys that are not strings,
  as an `Assignee` is, which MessagePack allows and JSON does not. Those go to JSON as lists of
  pairs.

A plain HTTP API, with an OpenAPI document made from the same catalogue, is a second thin layer
over it, added once something other than an agent needs one, such as a script run by CI. As
neither holds logic of its own, adding it later costs little.

## Getting it right without reading help

Agents seldom read documentation unless made to. They learn from what is already in front of them,
so that is where the information goes.

- **MCP instructions.** The guide hosts put into the model's context on connecting: the concepts in
  a page, as plans and their tasks, groups and milestones, specs with levels, groups, requirements
  and links down, events of a spec's lifecycle, edits kept on an event, and milestones tied to
  events. Most mistakes come from not knowing the model, not from not knowing a schema.
- **Tools the size of a task.** Built: `create_plan`, `add_task`, `edit_task`, `add_milestone`,
  `edit_milestone`, `add_task_group`, `edit_task_group`, `remove_plan_item`, `tie_milestone`,
  `create_spec`, `add_level`, `edit_level`, `add_spec_group`, `add_requirement`, `edit_requirement`,
  `link_requirements`, `move_spec_items`, `remove_spec_item`, `add_event`, `edit_event`,
  `sign_off_event` and `complete_event`. The plan item tools take `description`, in markdown.
  Each says when to use it, takes `dry_run`, and makes one
  or more ordinary updates in order, all or none, so `add_task` can name the task's group,
  duration, dependencies and workers at once. A spec edit can be kept on an event with `on_event`.
  `apply_update` stays for anything else, and takes `updates`, a list made in order, all or none,
  so a dry run can try a change and what follows from it together.
- **Names as well as ids.** Wherever an id is taken a name is too: a plan, spec, task, group or
  event by name, a level by name or prefix, a requirement by key (`MIS-1`) or statement, a person
  by name or email, compared without case. `read_plan` and `read_spec` give outlines that use the
  same names, with ids beside them; `full` gives the raw structure. A name that matches nothing
  lists what there is, and one that matches more than one thing lists their ids.
- **What can be done next.** Each item returned says what the token may do with it, for example
  `"actions": ["edit", "link", "complete"]`, with the ids filled in, so reading something shows what
  to do with it.
- **Errors that teach.** A refused request says what was wrong and where (`expected an event, by id
  or name, at .tie`), the shape that operation takes, and an example put right. Agents correct
  themselves from errors far more reliably than from documentation.
- **A dry run says what it would do.** Built: every change, tried or made, returns `summary`, a
  line for each thing in the tools' own words, as `Rover: adds requirement SYS-9 "..." to group
  Power, linked to CMP-2` or `Rover build: task "Build": duration 5 → 8; status NotStarted →
  InProgress`. A spec's lines come from the same comparison its history keeps. `details` adds
  every field of the tenant that differs, by path.
- **What a change moves in the schedule.** Built: a real change waits, up to ten seconds, for the
  scheduling thread to take it in, compares the schedule with the one before it, and lists in
  `dates` what moved: plan ends and targets, then milestones, then what newly breaks a constraint
  or cannot be placed, then tasks and groups, old date to new. If the schedule has not caught up
  in time it says so and gives the change's `seq`. A dry run lists them only with `with_dates`,
  as it costs a scheduling run of its own: the copy it tried is scheduled off the actor, starting
  from what the last search found, so it places things as the scheduling thread would. Every
  answer gives `seq`, and `read_plan` with `after_seq` waits until its dates take that change in.
- **Help one step away.** Built: `help` gives, by topic, the shape and examples of each kind of
  update (`Plan.Task`, `Spec.Requirement`, ...), made from the types so they stay right, and how
  scheduling and statuses work. The tools' own descriptions stay short and point to it, as they are
  in every session's context and help is fetched only when needed.

## The MCP server

- Part of the server, at `/mcp`, over Streamable HTTP: JSON-RPC posted to the one endpoint, answered
  with JSON. It needs only `initialize`, `tools/list` and `tools/call` to start, small enough to
  write by hand over axum rather than take a framework for it.
- Tools that change something take `dry_run`, and carry MCP's hints: read only for reads,
  destructive for deletes, so hosts ask the person first where they should.
- Later, resources for the tenant's overview, each plan and each spec, with templates, and
  subscriptions told of changes from the update stream; each also reachable by a tool, for hosts
  that do not let the model read resources.
- Later, a few prompts, such as reviewing a spec before an event, or finding plan work no
  requirement lists.

## Build order

1. Tokens: made, listed and revoked, hashed in the tenant's database, and recorded with every
   change. Built.
2. `/mcp` taking only tokens, with the instructions, the reads, and `apply_update` with dry runs and
   errors that teach. Built.
3. Tools the size of a task, and names in place of ids. Built; next, what each item read can do
   next, and the history page showing and filtering
   `via`.
4. Scopes for tokens, short lived tokens, then OAuth for MCP hosts.

Each step is useful without the next: after the second, an agent can read everything, try any
change as a dry run, and make it.

## Open

- A plain HTTP API, only once there is a use for it other than an agent.
- Whether a token can be scoped finer than plans and specs, such as one level of a spec.
- Whether an agent's changes to a spec are kept on an event of its own by default, for a person to
  review before they are made.
- How many requests a token may make, and what happens past that.
- Whether the API waits for the schedule after a change to a plan, or says it is being worked out.
