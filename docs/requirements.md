# Requirements

Decisions for requirements management, a page next to plans. It follows NASA systems engineering
(NPR 7123.1, the NASA Systems Engineering Handbook SP-2016-6105) without making anyone use all of
it: the whole process is possible, a lighter one is the default, and each spec chooses how strict
it is. Nothing here is built yet.

## Specs and levels

- A spec is a whole collection of requirements, made freely by users. Each spec is a card on the
  requirements page, as plans are on theirs.
- A spec has an ordered list of levels, each named freely, for example Customer Requirements >
  System Requirements > Subsystem Requirements > Component Requirements, or just two.
- Settings follow the same hierarchy: the spec, then each level (its name, its rules, and so on).
- Reordering levels is refused if it would turn any link upside down, and says which.
- Deleting a level is refused until everything in it has been moved out.

## Requirements and groups

- A requirement is the same data at every level. It belongs to one level and sits in at most one
  group.
- Groups belong to a level and nest. A requirement or a group can move between groups and levels;
  a group moves with everything in it.
- There is no separate product breakdown structure: groups, named after the parts of the system if
  wanted, do that job.

## Links

- A link goes from an item on a higher level down to an item on a lower one, and may skip levels.
- The upper end is always a requirement. The lower end is a requirement or a group; linking down to
  a group means the upper requirement needs everything in the group, through nested groups.
- There are no links within a level. As every link points down, the links can never loop, so the
  server only checks that each link points to a lower level.
- An item shows its links up and its links down as separate lists.

### Moving an item between levels

The move repairs only the links it would turn sideways or upwards.

- Moving up: links to parents now on its level or below are dropped, and replaced by those parents'
  own parents, walking up until they are above the new level. Links down are kept, and may now
  skip levels.
- Moving down: links to children now on its level or above are dropped, with nothing in their
  place. Links to parents are kept, and may now skip levels.
- A group's move applies the same to each item in it, and to the links down to the group itself.

## Satisfaction

- By default a requirement is satisfied by its own proof only; its links are traceability.
- A level can choose otherwise (satisfied by what it links down to, or needing both), and a group
  can override its level; a nested group inherits from the group it is in, and the nearest setting
  wins.
- A group is satisfied when everything in it is, each by its own rule.
- Each requirement shows its own state and, apart from it, how what it links down to is doing (for
  example `4/5 below`), so a review sees the level below whatever the rule.

## Baselines

- Spec wide tools baseline a whole level or a group, to freeze part of a spec and leave the rest
  free. Single requirements are not baselined on their own.
- Mixed states only warn, for example a frozen requirement whose parent has changed since.
- Moving an item into or out of a baselined level or group is a change to that baseline.
- Adding an item to a group changes the group's baseline only. A parent linked to the group keeps
  its own baseline, as its statement has not changed; its `below` state can.

## The page

- Landing: a card for each spec, favourites first, showing how much is satisfied.
- Inside a spec, on a wide screen, three levels at once: the one being worked on in the middle, the
  one above to the left with parents, and the one below to the right with children. `h` `l` move
  between levels, sliding the window, and `j` `k` move within one.
- Nothing selected: the side columns follow the items linked to what is visible in the middle.
- An item selected stays selected while moving between levels, and every column shows only the
  items connected to it, directly or through other levels.
- To link, a side column goes into a link mode that shows all its items again, with those linked
  ticked, and `/` filters it.
- As the screen narrows the side columns become smaller summaries, then slivers. As the selection
  stays put while moving between levels, the connected items can still be seen one level at a time.
- Connections are shown by filtering and order, direct links marked apart from those through
  other levels. Lines drawn between columns may come later.

## The middle column

- A vertical list of requirements in their own order. Groups are drawn round their items as rounded
  borders, as task groups are on the chart, and start expanded.
- Each group has its own desaturated pastel colour, worked out from its id so every client agrees
  and nothing is stored, so groups can be told apart while scrolling.
- Groups do not indent their items: every requirement starts at the same left edge, and space is
  left at both edges of the list for the thin borders of nested groups, narrower for each group
  further out.
- A requirement has a short statement, always, and a longer document made with it.
- Several items can be selected at once, to act on together.
- The arrows and `j` `k` move a highlight over requirements only, so the list can be read without
  opening anything. Where a group, or the level, has no requirements, the highlight can also land on
  the empty space, so that something can be made there.
- Enter selects the highlighted requirement, which expands in place, down the list, to show all its
  details. `e` starts editing it.
- The side columns follow the highlight, and the selection.
- A new requirement goes in the group of the selected requirement, or in the selected group.
- `z` collapses the group the highlight is in and `x` expands it; `Z` and `X` do every group.
- Moving a requirement to another level makes it anew there with a new key, and its old key goes.

## Edit targets

- Every edit goes to a target. The default, Ad Hoc, makes the change at once, and is refused where
  a level's rules forbid changing what is baselined.
- An upcoming event of the lifecycle can be the target instead, a small change request or a whole
  review such as a CDR, and the edits are kept on it until it happens.
- With an event as the target, the spec is shown as it would be once that event has happened.
- Changes against a baseline show as blue for an edit, green for an addition, and red struck
  through for a removal.
- History is linear: the changes of the events before the one targeted stack under its own. Only
  the targeted event's own changes are coloured; those stacked under it show fainter.
- With an event targeted, every edit goes to it, frozen or not, until Ad Hoc is chosen again.
- An earlier change that meets a later one (an Ad Hoc edit, or an earlier event's) warns on the
  later event, and a deletion wins over an edit.
- New items in a change set have their keys reserved when they are staged.

## The lifecycle

- A spec has one lifecycle, which can be seen and edited: a dotted line, scrolled sideways, loosely
  tied to the calendar, with each event's name beside it. It is a tall strip that comes in over the
  top of the spec page from its edge.
- On it are past baselines and future ones, and named reviews, each with an icon that can be
  changed.
- An event can carry a baseline of a scope (levels and groups), which is frozen when the event is
  completed.
- Clicking an event opens a whole page for it: its review set, and lists of links to files or pages
  outside Plinko.
- An event is resolved on its page, in a draft that can be edited until it is completed.
- A completed event is amended by an amendment, an event of its own that slots in just after it,
  before everything else. A baseline carried by the event then means its last revision. Only the
  latest completed event can be amended.
- Events are completed in order: one cannot be while an earlier one is still open.

### Review sets

An event has a review set rather than a change set, of items of several kinds, and everything an
event does is one of them. Every item needs a decision before the event is completed.

- A change: an edit made with the event as the target, accepted, rejected, and so on.
- A satisfaction check: a requirement, a group, or every requirement of a level must be satisfied
  (completed or dropped) by the event, for example "this subsystem has all its requirements
  satisfied". The review decides whether to go on and pass, which it may even when they are not.
- A baseline: a scope (levels and groups) to freeze, frozen when the event is completed if the
  decision is to freeze it. An event can freeze several scopes, or none.

### Order and dates

- Events have no date of their own by default. Only their order matters, and the line spaces those
  without a date evenly between the events either side.
- An event can have a target date, which places it on the line. A target date out of order with the
  events' order warns, and the order wins.
- The sideways zoom is set so events are neither bunched together nor far apart; the line scrolls.

### Tying an event to a milestone

- A milestone in a plan can be tied to an event; events need not be. Until the event is completed
  the milestone cannot be done, and it is held no earlier than today; once completed, no earlier
  than the day it was.
- The milestone shows an icon for the tie, and a line in its panel saying `Spec Timeline Link:` and
  the event, with only the event's name if the spec is not visible to the viewer.
- The order of the events holds for their milestones: a milestone tied to a later event is
  scheduled no earlier than one tied to an earlier event (the same day is fine), across plans too,
  so one that would move ahead is held back. Only the milestones of tied events next to each other
  in the order need this, as events without a milestone have no date. These are dependencies the scheduler plans around, and a tie, or a change of order,
  that would make a loop with the plans' own dependencies is refused, as a loop is anywhere else.

## Completing a requirement

- A requirement is completed or dropped by hand.
- It has two sets of attached information, like data blocks: one for the requirement and one for
  its completion. For now each holds link lists and a Markdown document.
- Trying to complete a requirement opens a floating window to add or review its completion
  information first.
- Completing, dropping or reopening takes effect at once, whatever the edit target, as it changes
  the requirement's state and not what it says. Its completion information changes at once too;
  the information attached to the requirement itself changes through the edit target.
- A requirement satisfied by what it links down to has nothing to complete by hand: its state
  comes from the items below it.

## Comparing

- The spec can be compared against an earlier or a later event of the timeline, to see quickly what
  changed between them.
- Items added are green, changed blue, and removed red and struck through.
- Within a changed item, what changed is in bold blue: its short statement, its document, its
  state, and so on.
- A document is compared block by block: changed blocks in bold blue, added ones green, removed ones
  red and struck through.
- A move between levels is a removal and an addition. A move between groups of a level is a change,
  with the group in bold blue.

## People

- A requirement has a single owner, a placeholder when it is made.
- The requirement and its completion can each have a people data block: a list pairing each person
  with a descriptor, for example the letters of RACI. It is information only and gives no
  permission.
- A descriptor is typed freely for one entry, or picked from those pinned for the whole spec or set
  for the whole tenant, which are offered first. They are not the tenant's tags.
- Anyone who can edit any part of a spec can pin a descriptor for it. Only admins set the tenant's,
  in the tenant's settings.
- Someone who stops seeing the spec is swapped for a placeholder wherever they were.

## Permissions

- A spec is private, read only, or public, which only the spec as a whole has.
- The spec's settings have two bins, viewers and editors, which take people and user groups. Levels
  and groups have an editors bin only, holding for everything inside them, so someone who is an
  editor of a group can make and change the items in it. Requirements have no bins: their scope's
  editors and their owner change them.
- Only someone who can see the spec can be put in any bin. In a private spec, as in a private plan,
  only those in the spec's bins see it. Whoever makes a spec starts as an editor of it.
- A spec always keeps an editor of the spec as a whole: the last one cannot leave or be taken out,
  so no spec is left for admins to clean up.
- Read only makes everyone a viewer, so the viewers bin is greyed out; public makes everyone an
  editor, so both are. Those in them are kept, for if the spec goes private again.
- The people of a spec are everyone who can see it.
- A requirement's owner can change everything of it except deleting it, including dropping it,
  completing it and its data blocks.
- Only editors of the spec as a whole complete events and change the levels, rules and bins.
- Rules apply the same way down the scopes: the spec, then a level, then a group, then a
  requirement.
- Admins see and change every spec, as they do every plan.

## History

Everything done on a spec is recorded with who did it and when, sign offs included, and can be seen
in its history.

- A spec's history is the record of who made and signed off each change, so it is kept apart from
  the update log, in a history of its own in the tenant's database: the log may one day be pruned,
  and the spec's history must not go with it.
- It is written with the update, in the same transaction, so the two never disagree.
- Each entry holds what changed, field by field, with what it was before and after, so it reads the
  same however the model changes later, with no replaying.
- The spec's history is never pruned or collapsed, whatever is done to the log of a large tenant.
- It is tamper evident: each entry holds a hash of the one before it, so an entry changed or taken
  out breaks the chain.
- Evident is not proof against someone who rebuilds the whole chain, so the hash of its latest entry
  is recorded where it leaves the database: an event completed and signed off records it, and its
  page, and anything exported from it, shows it. A copy of that record proves the history up to the
  review has not changed since.
- An entry's bytes are kept exactly as written and never rewritten. Each entry says which version of
  its format it is in, and its values are stored as plain named values, so old entries are read
  without the model's types. A newer store adds to entries, or moves their bytes as they are.

Everything is kept in the history. Restoring an item to a state from its history is a change of its
own, made through the edit target, and nothing is taken out of the history. A requirement's history
reads two ways:

- As a changelog: every edit to the item, whatever its target, by the date it was applied and who
  made it.
- By edit target: the changes each event brought, each jumping to its event on the timeline. Ad Hoc
  changes there are ticks part way along the timeline.

## Statements

- The short statement is plain text. The longer document is Markdown, shown rendered. Clicking a
  block (a paragraph, heading, list or table) edits only that block, which renders again on
  leaving it; a toolbar and shortcuts add the formatting, and tables have a small grid editor. The
  raw Markdown of the whole document is a view that is not the default.
- Markdown renders with `pulldown-cmark` in the client, with raw HTML shown as text.

## Plans

- Links to plan work are a kind of data block: a list of plan items (tasks, milestones, groups,
  buffers, delays) that the requirement links to.
- Like any data block it can be in the requirement's information, which changes through the edit
  target, or in its completion information, as evidence, which changes at once.
- Only plans the person can see can be linked from.
- Deleting a plan item drops it from every such list. The question before deleting it says that it
  is linked from requirements in a spec, and warns when one of them is baselined.
- Removing a plan drops all of its items from the lists in the same way.
- The floating window for completing a requirement lists the plan items it links to with their
  statuses, so whether they are done shows at a glance before it is marked complete. Items from the
  requirement's own information and from its completion information show in two sections. A task
  group shows how much of it is done, for example `4/6`, and full once everything in it is complete
  or dropped. An item in a plan the person cannot see shows as such, without its status.
- A plan item has a data block, always there and not removable while it has any, listing the
  requirements that link to it. It also lists those that link to a task group it is in, through
  every group above it, marked as through the group.

## Build order

Each phase ships on its own, and leaves what is built usable.

1. **Specs.** `server/src/requirements/`: `Spec` with its levels, nested groups and requirements
   (key, statement, state, owner), the spec's visibility and bins, and the bins of levels and
   groups. `TenantUpdateType::Spec`, applied and authorised in `Tenant` as plans are, with
   `#[serde(default)]` on the tenant's specs so old snapshots load. Specs in `visible_to`, and in
   what `net/actor.rs` sends and resumes (`sent_to`, `changes_visibility`). The spec history
   table, written with every spec update from the start. The client: a
   Requirements tab next to Plans, the page of spec cards with favourites, and spec settings. A
   new kind of update, so 0.4.0.
2. **The middle column.** One level at a time: the list, group borders and colours, highlight and
   selection, expanding in place, making, editing through a `Draft`, moving within the level,
   multi-select, `z` `x`, and the page's keys in `help.rs`.
3. **Links and the three columns.** Links down to requirements and groups, checked to point down a
   level, the repair of links when an item moves between levels, the side columns following the
   highlight and selection, link mode, and narrow screens.
4. **Information and completion.** The Markdown document block and its block editor, link lists,
   the people block with descriptors (pinned for a spec, and the tenant's in its settings),
   completion information, completing and dropping in the floating window, and satisfaction with
   its rules per level and group and the `below` state.
5. **Plan work.** The block of plan items, dropping deleted items, the question before deleting
   one, the statuses in the completion window, and the requirements block on plan items, through
   their groups.
6. **History.** The spec history table, written with each update, a request for the history of a
   spec or an item, filtered as broadcasts are, the changelog of a requirement and of a spec, and
   restoring. The table is written from phase 1, so no history is lost before this phase shows it.
7. **The timeline.** Events, their order and target dates, the strip, the page of an event, review
   sets (changes, satisfaction checks, baselines), completing events in order with sign offs,
   amendments, and the rules on what is baselined.
8. **Edit targets.** Staging edits on an event, the spec shown as it will be after it (worked out in
   the client, from the shared crate), diff colours, stacking, the warnings where changes meet,
   keys reserved when staged, and comparing against other events.
9. **Milestones tied to events.** Holding a milestone until its event is completed, the order of
   events held across plans in the scheduler, refusing loops, and the line in the milestone's
   panel.

## Open

- Baseline mechanics: naming and comparing.
- What other kinds of item a review set can hold.
