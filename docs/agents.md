# Agents

Decisions for letting AI agents work in a tenant directly, instead of through the web page: a
connection of their own, signed in with a token, an HTTP API under `/api/unstable/`, and an MCP
server over it. Nothing here is built yet.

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

- Agents have routes of their own: `/api/unstable/` for HTTP and `/mcp` for MCP. These take only a
  bearer token, `Authorization: Bearer <token>`, and refuse the session cookie; the web page's
  routes and its socket refuse tokens. A token taken from an agent cannot drive a browser, and a
  browser's session cannot drive an agent.
- `unstable` says the API changes with the app, as the internal types it is generated from do. A
  stable version comes later, if at all, once what agents use has settled.
- Everything an agent does goes through the same path as the web page's updates: the same checks of
  rights and rules, the same update log, the same spec history, and it shows live to everyone
  watching. Nothing is possible by API that is not possible on the page.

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
- Every change records the token with its user, so the history says "Admin, by the token Release
  agent", and a spec's history can be read for what an agent did.

## The API

All JSON. `{id}` is an id or a name, as below.

- `GET /api/unstable/help`: everything the API does, as an OpenAPI document, which many agents and
  tools already read. It is generated from the Rust types, with schemars, so it cannot fall behind
  them, and the types' doc comments become its descriptions. It says the app's version.
- `GET /api/unstable/tenant`: an overview of what the token sees: plans, specs and people, with ids
  and names, and no more, as a place to start.
- `GET /api/unstable/plans/{id}`, `GET /api/unstable/specs/{id}`, and their items: each as the token's
  user may see it, the same view the web page's socket sends.
- `POST /api/unstable/update`: one update, as the web page sends it, a `TenantUpdateType`.
  `?dry_run=true` checks and applies it to a copy, commits nothing, and says what would happen.
- A spec's history, a plan's schedule, and search by name across what the token sees.

The internal types do not all go to JSON as they are: some maps have keys that are not strings, as
an `Assignee` is, which MessagePack allows and JSON does not. Those go to JSON as lists of pairs.

## Getting it right without reading help

Agents seldom read documentation unless made to. They learn from what is already in front of them,
so that is where the information goes.

- **MCP instructions.** The guide hosts put into the model's context on connecting: the concepts in
  a page, as plans and their tasks, groups and milestones, specs with levels, groups, requirements
  and links down, events of a spec's lifecycle, edits kept on an event, and milestones tied to
  events. Most mistakes come from not knowing the model, not from not knowing a schema.
- **Tools the size of a task.** `add_requirement`, `link_requirements`, `tie_milestone_to_event`,
  `complete_event`, `add_task`, `move_task` and the like, named verb then noun, each description
  saying when to use it, about twenty to thirty in all; and `apply_update` for anything else.
- **Names as well as ids.** Wherever an id is taken a name is too: `MIS-1`, `Rover › CDR`,
  `Collab plan › Design reviewed`. Everything returned gives both. Ids made up or mixed up are the
  commonest way agents go wrong, and a name that matches more than one thing is refused, listing
  them.
- **What can be done next.** Each item returned says what the token may do with it, for example
  `"actions": ["edit", "link", "complete"]`, with the ids filled in, so reading something shows what
  to do with it.
- **Errors that teach.** A refused request says what was wrong and where (`expected an event, by id
  or name, at .tie`), the shape that operation takes, and an example put right. Agents correct
  themselves from errors far more reliably than from documentation.
- **A dry run says what it would do.** What would change, as the spec history words it, and what it
  would move: "the milestone moves from 3 Dec to 9 Dec", "this would make a loop with the plan's
  dependencies". A bare "ok" teaches nothing.
- **Help one step away.** Every response has `Link: </api/unstable/help>; rel="describedby"`, and
  every error names the part of the help for its operation.

## The MCP server

- Part of the server, at `/mcp`, over Streamable HTTP, built on rmcp, the Rust SDK. It is a thin
  layer over the API: each tool calls the same code as an endpoint, so the two cannot disagree.
- One list of operations makes the help, the OpenAPI document and the MCP tools, each operation
  with its name, description, input, rights and whether it changes anything.
- Tools that change something take `dry_run`, and carry MCP's hints: read only for reads,
  destructive for deletes, so hosts ask the person first where they should.
- Resources for the tenant's overview, each plan and each spec, with templates, and subscriptions
  told of changes from the update stream; each also reachable by a tool, for hosts that do not let
  the model read resources.
- A few prompts, such as reviewing a spec before an event, or finding plan work no requirement
  lists.

## Build order

1. Tokens: made, scoped, listed and revoked in preferences, hashed in the tenant's database, and
   recorded with every change.
2. The agent routes, refusing cookies, with the read endpoints and `help` generated from the types.
3. `update`, with dry runs and errors that teach.
4. The MCP server: instructions and `apply_update` first, then the tools the size of a task, then
   names in place of ids.
5. Short lived tokens, then OAuth for MCP hosts.

Each step is useful without the next: after the third, an agent can read everything and propose
changes as dry runs.

## Open

- Whether a token can be scoped finer than plans and specs, such as one level of a spec.
- Whether an agent's changes to a spec are kept on an event of its own by default, for a person to
  review before they are made.
- How many requests a token may make, and what happens past that.
- Whether the API waits for the schedule after a change to a plan, or says it is being worked out.
