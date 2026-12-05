// modules {{{
use chrono::{DateTime, NaiveDate, Utc};
use plinko::{
    common::{crud::Crud, error::PlinkoResult, short_id::ShortId},
    multitenancy::tenant_update::PlanTenantUpdate,
    multitenancy::{
        tenant::Tenant,
        tenant_update::{TenantUpdate, TenantUpdateType},
        user::{NewTenantLoginUser, Role},
        user_group::NewTenantUserGroup,
    },
    planner::{
        items::parent::Parent, items::task::NewTask, plan::NewPlan, plan_update::PlanUpdate,
    },
    requirements::{
        block::{Block, BlockKind, Person, WebLink, Work},
        history::{Kind, Op},
        spec::{Access, Member, Overrides, Place, Rule, Rules, State, Who},
        timeline::{
            Checked, Decision, EventPatch, EventUpdate, Frozen, Mark, NewEvent, NewReviewItem,
            Outcome, ReviewKind, ReviewPatch, compare,
        },
        update::{
            GroupPatch, LevelPatch, NewGroup, NewLevel, NewRequirement, NewSpec, RequirementPatch,
            Scope, SpecTenantUpdate, SpecUpdate,
        },
    },
    store::Store,
};
use uuid::Uuid;
// }}}

// helpers {{{
fn time() -> DateTime<Utc> {
    DateTime::from_timestamp(978307200, 0).unwrap()
}

struct World {
    tenant: Tenant,
    root: Uuid,
    spec: ShortId,
}

fn apply(tenant: &mut Tenant, actor: Uuid, update: TenantUpdateType) -> PlinkoResult<()> {
    tenant.apply_update(TenantUpdate {
        via: plinko::multitenancy::tenant_update::Via::default(),
        time: time(),
        actor,
        update_type: update,
    })
}

fn to_spec(spec: ShortId, update: SpecUpdate) -> TenantUpdateType {
    TenantUpdateType::Spec(SpecTenantUpdate::Update(spec, Box::new(update)))
}

impl World {
    fn new() -> Self {
        let mut tenant = Tenant::new(
            ShortId::new(),
            "Tenant".to_string(),
            NaiveDate::from_ymd_opt(2024, 1, 1).unwrap(),
        );
        let root = *tenant.users().keys().next().unwrap();
        let spec = ShortId::new();
        let new = NewSpec {
            id: spec,
            name: "Rover".to_string(),
            access: Access::Private,
        };
        apply(
            &mut tenant,
            root,
            TenantUpdateType::Spec(SpecTenantUpdate::Add(new)),
        )
        .unwrap();
        Self { tenant, root, spec }
    }

    fn send(&mut self, actor: Uuid, update: SpecUpdate) -> PlinkoResult<()> {
        apply(&mut self.tenant, actor, to_spec(self.spec, update))
    }

    fn level(&mut self, name: &str, prefix: &str) -> Uuid {
        let id = Uuid::new_v4();
        let after = self.tenant.specs()[&self.spec]
            .levels()
            .last()
            .map(|l| l.id());
        let new = NewLevel {
            id,
            name: name.to_string(),
            prefix: prefix.to_string(),
            after,
        };
        self.send(self.root, SpecUpdate::Level(Crud::Add(new)))
            .unwrap();
        id
    }

    fn group(&mut self, level: Uuid, group: Option<Uuid>, name: &str) -> Uuid {
        let id = Uuid::new_v4();
        let new = NewGroup {
            id,
            name: name.to_string(),
            place: Place { level, group },
            after: None,
        };
        self.send(self.root, SpecUpdate::Group(Crud::Add(new)))
            .unwrap();
        id
    }

    fn requirement(&mut self, level: Uuid, group: Option<Uuid>, statement: &str) -> Uuid {
        let id = Uuid::new_v4();
        let new = NewRequirement {
            id,
            statement: statement.to_string(),
            document: String::new(),
            place: Place { level, group },
            after: None,
        };
        self.send(self.root, SpecUpdate::Requirement(Crud::Add(new)))
            .unwrap();
        id
    }

    fn link(&mut self, from: Uuid, to: Vec<Member>) -> PlinkoResult<()> {
        let patch = RequirementPatch {
            id: from,
            links: Some(to),
            ..Default::default()
        };
        self.send(self.root, SpecUpdate::Requirement(Crud::Update(patch)))
    }

    fn key(&self, id: Uuid) -> String {
        self.tenant.specs()[&self.spec].requirements()[&id]
            .key()
            .to_string()
    }

    fn links(&self, id: Uuid) -> Vec<Member> {
        self.tenant.specs()[&self.spec].requirements()[&id]
            .links()
            .to_vec()
    }

    fn user(&mut self, role: Role) -> Uuid {
        let id = Uuid::new_v4();
        let new = NewTenantLoginUser {
            id,
            name: "Someone".to_string(),
            email: format!("{id}@example.com"),
            role,
        };
        apply(
            &mut self.tenant,
            self.root,
            TenantUpdateType::User(Crud::Add(new)),
        )
        .unwrap();
        id
    }

    fn bin(&mut self, scope: Scope, editors: bool, who: Who, present: bool) -> PlinkoResult<()> {
        let update = SpecUpdate::Bin {
            scope,
            editors,
            who,
            present,
        };
        self.send(self.root, update)
    }
}
// }}}

// structure {{{
#[test]
fn keys_follow_each_level_s_prefix_and_never_come_back() {
    let mut w = World::new();
    let system = w.level("System", "SYS");
    let a = w.requirement(system, None, "The rover shall drive");
    let b = w.requirement(system, None, "The rover shall steer");
    assert_eq!(
        (w.key(a), w.key(b)),
        ("SYS-1".to_string(), "SYS-2".to_string())
    );
    w.send(w.root, SpecUpdate::Requirement(Crud::Remove(b)))
        .unwrap();
    let c = w.requirement(system, None, "The rover shall stop");
    assert_eq!(w.key(c), "SYS-3");
}

#[test]
fn a_new_item_goes_after_the_one_given_and_first_for_none() {
    let mut w = World::new();
    let system = w.level("System", "SYS");
    let a = w.requirement(system, None, "a");
    let b = w.requirement(system, None, "b");
    let c = Uuid::new_v4();
    let new = NewRequirement {
        id: c,
        document: String::new(),
        statement: "c".to_string(),
        place: Place {
            level: system,
            group: None,
        },
        after: Some(Member::Requirement(b)),
    };
    w.send(w.root, SpecUpdate::Requirement(Crud::Add(new)))
        .unwrap();
    let members = w.tenant.specs()[&w.spec].levels()[0].members().to_vec();
    let order = [b, c, a].map(Member::Requirement);
    assert_eq!(members, order.to_vec());
}

#[test]
fn links_point_down_only_and_to_what_exists() {
    let mut w = World::new();
    let customer = w.level("Customer", "CUS");
    let system = w.level("System", "SYS");
    let need = w.requirement(customer, None, "need");
    let other = w.requirement(customer, None, "other");
    let shall = w.requirement(system, None, "shall");
    let wheels = w.group(system, None, "Wheels");
    assert!(w.link(need, vec![Member::Requirement(shall)]).is_ok());
    assert!(w.link(need, vec![Member::Group(wheels)]).is_ok());
    // sideways, up, missing, twice
    assert!(w.link(need, vec![Member::Requirement(other)]).is_err());
    assert!(w.link(shall, vec![Member::Requirement(need)]).is_err());
    assert!(
        w.link(need, vec![Member::Requirement(Uuid::new_v4())])
            .is_err()
    );
    let twice = vec![Member::Requirement(shall), Member::Requirement(shall)];
    assert!(w.link(need, twice).is_err());
    assert_eq!(w.links(need), vec![Member::Group(wheels)]);
}

#[test]
fn levels_reorder_only_when_no_link_would_turn_upside_down_and_go_only_when_empty() {
    let mut w = World::new();
    let customer = w.level("Customer", "CUS");
    let system = w.level("System", "SYS");
    let need = w.requirement(customer, None, "need");
    let shall = w.requirement(system, None, "shall");
    w.link(need, vec![Member::Requirement(shall)]).unwrap();
    let up = LevelPatch {
        id: system,
        after: Some(None),
        ..Default::default()
    };
    assert!(w.send(w.root, SpecUpdate::Level(Crud::Update(up))).is_err());
    assert_eq!(w.tenant.specs()[&w.spec].levels()[0].id(), customer);
    assert!(
        w.send(w.root, SpecUpdate::Level(Crud::Remove(system)))
            .is_err()
    );
    w.send(w.root, SpecUpdate::Requirement(Crud::Remove(shall)))
        .unwrap();
    // the link went with it
    assert!(w.links(need).is_empty());
    w.send(w.root, SpecUpdate::Level(Crud::Remove(system)))
        .unwrap();
}

#[test]
fn a_group_cannot_go_inside_itself_and_goes_only_when_empty() {
    let mut w = World::new();
    let system = w.level("System", "SYS");
    let outer = w.group(system, None, "Outer");
    let inner = w.group(system, Some(outer), "Inner");
    let into_inner = SpecUpdate::Move {
        items: vec![Member::Group(outer)],
        to: Place {
            level: system,
            group: Some(inner),
        },
        after: None,
    };
    assert!(w.send(w.root, into_inner).is_err());
    assert!(
        w.send(w.root, SpecUpdate::Group(Crud::Remove(outer)))
            .is_err()
    );
    let rename = GroupPatch {
        id: inner,
        name: Some("Wheels".to_string()),
        ..Default::default()
    };
    w.send(w.root, SpecUpdate::Group(Crud::Update(rename)))
        .unwrap();
    assert_eq!(w.tenant.specs()[&w.spec].groups()[&inner].name(), "Wheels");
}
// }}}

// moving between levels {{{
#[test]
fn moving_up_takes_the_parents_of_the_parents_it_passes_and_keeps_its_children() {
    let mut w = World::new();
    let customer = w.level("Customer", "CUS");
    let system = w.level("System", "SYS");
    let sub = w.level("Subsystem", "SUB");
    let part = w.level("Component", "CMP");
    let need = w.requirement(customer, None, "need");
    let shall = w.requirement(system, None, "shall");
    let motor = w.requirement(sub, None, "motor");
    let bolt = w.requirement(part, None, "bolt");
    w.link(need, vec![Member::Requirement(shall)]).unwrap();
    w.link(shall, vec![Member::Requirement(motor)]).unwrap();
    w.link(motor, vec![Member::Requirement(bolt)]).unwrap();
    let up = SpecUpdate::Move {
        items: vec![Member::Requirement(motor)],
        to: Place {
            level: system,
            group: None,
        },
        after: None,
    };
    w.send(w.root, up).unwrap();
    // its parent is now on its level, so that parent's parent takes it
    assert!(w.links(shall).is_empty());
    assert!(w.links(need).contains(&Member::Requirement(motor)));
    assert_eq!(w.links(motor), vec![Member::Requirement(bolt)]);
    assert_eq!(w.key(motor), "SYS-2");
}

#[test]
fn moving_down_loses_the_children_it_passes_and_keeps_its_parents() {
    let mut w = World::new();
    let customer = w.level("Customer", "CUS");
    let system = w.level("System", "SYS");
    let sub = w.level("Subsystem", "SUB");
    let need = w.requirement(customer, None, "need");
    let shall = w.requirement(system, None, "shall");
    let motor = w.requirement(sub, None, "motor");
    w.link(need, vec![Member::Requirement(shall)]).unwrap();
    w.link(shall, vec![Member::Requirement(motor)]).unwrap();
    let down = SpecUpdate::Move {
        items: vec![Member::Requirement(shall)],
        to: Place {
            level: sub,
            group: None,
        },
        after: None,
    };
    w.send(w.root, down).unwrap();
    assert!(w.links(shall).is_empty());
    assert_eq!(w.links(need), vec![Member::Requirement(shall)]);
    assert!(w.key(shall).starts_with("SUB-"));
}

#[test]
fn a_group_moves_with_everything_in_it() {
    let mut w = World::new();
    let system = w.level("System", "SYS");
    let sub = w.level("Subsystem", "SUB");
    let outer = w.group(system, None, "Power");
    let inner = w.group(system, Some(outer), "Battery");
    let cell = w.requirement(system, Some(inner), "cell");
    let down = SpecUpdate::Move {
        items: vec![Member::Group(outer)],
        to: Place {
            level: sub,
            group: None,
        },
        after: None,
    };
    w.send(w.root, down).unwrap();
    let spec = &w.tenant.specs()[&w.spec];
    assert_eq!(spec.groups()[&inner].place().level, sub);
    assert_eq!(spec.requirements()[&cell].place().level, sub);
    assert_eq!(spec.requirements()[&cell].place().group, Some(inner));
    assert!(w.key(cell).starts_with("SUB-"));
}
// }}}

// permissions {{{
#[test]
fn a_private_spec_is_seen_only_by_its_bins_and_admins() {
    let mut w = World::new();
    let member = w.user(Role::Member);
    let admin = w.user(Role::Admin);
    assert!(!w.tenant.visible_specs(&member).contains(&w.spec));
    assert!(w.tenant.visible_specs(&admin).contains(&w.spec));
    assert!(w.tenant.visible_specs(&w.root).contains(&w.spec));
    w.bin(Scope::Spec, false, Who::User(member), true).unwrap();
    assert!(w.tenant.visible_specs(&member).contains(&w.spec));
    // a viewer changes nothing
    assert!(
        w.send(member, SpecUpdate::Rename("Mine".to_string()))
            .is_err()
    );
    w.send(w.root, SpecUpdate::Access(Access::ReadOnly))
        .unwrap();
    let other = w.user(Role::Member);
    assert!(w.tenant.visible_specs(&other).contains(&w.spec));
    assert!(
        w.send(other, SpecUpdate::Rename("Theirs".to_string()))
            .is_err()
    );
    w.send(w.root, SpecUpdate::Access(Access::Public)).unwrap();
    w.send(other, SpecUpdate::Rename("Theirs".to_string()))
        .unwrap();
}

#[test]
fn an_editor_of_a_group_changes_only_what_is_in_it() {
    let mut w = World::new();
    let system = w.level("System", "SYS");
    let power = w.group(system, None, "Power");
    let comms = w.group(system, None, "Comms");
    let editor = w.user(Role::Member);
    // they must see the spec first
    assert!(
        w.bin(Scope::Group(power), true, Who::User(editor), true)
            .is_err()
    );
    w.bin(Scope::Spec, false, Who::User(editor), true).unwrap();
    w.bin(Scope::Group(power), true, Who::User(editor), true)
        .unwrap();
    let add = |group| {
        SpecUpdate::Requirement(Crud::Add(NewRequirement {
            id: Uuid::new_v4(),
            document: String::new(),
            statement: "x".to_string(),
            place: Place {
                level: system,
                group: Some(group),
            },
            after: None,
        }))
    };
    w.send(editor, add(power)).unwrap();
    assert!(w.send(editor, add(comms)).is_err());
    // nor the rules or bins, which are the spec's editors'
    let rules = GroupPatch {
        id: power,
        rules: Some(Default::default()),
        ..Default::default()
    };
    assert!(
        w.send(editor, SpecUpdate::Group(Crud::Update(rules)))
            .is_err()
    );
}

#[test]
fn an_owner_changes_their_requirement_but_cannot_delete_it() {
    let mut w = World::new();
    let system = w.level("System", "SYS");
    let req = w.requirement(system, None, "shall");
    let owner = w.user(Role::Member);
    let set_owner = |who| {
        SpecUpdate::Requirement(Crud::Update(RequirementPatch {
            id: req,
            owner: Some(Some(who)),
            ..Default::default()
        }))
    };
    // only someone who sees the spec owns a requirement
    assert!(w.send(w.root, set_owner(owner)).is_err());
    w.bin(Scope::Spec, false, Who::User(owner), true).unwrap();
    w.send(w.root, set_owner(owner)).unwrap();
    w.send(owner, SpecUpdate::State(req, State::Completed))
        .unwrap();
    let edit = RequirementPatch {
        id: req,
        statement: Some("shall better".to_string()),
        ..Default::default()
    };
    w.send(owner, SpecUpdate::Requirement(Crud::Update(edit)))
        .unwrap();
    assert!(
        w.send(owner, SpecUpdate::Requirement(Crud::Remove(req)))
            .is_err()
    );
    // taken out of the spec, they are swapped for a placeholder
    w.bin(Scope::Spec, false, Who::User(owner), false).unwrap();
    assert_eq!(w.tenant.specs()[&w.spec].requirements()[&req].owner(), None);
}

#[test]
fn a_spec_keeps_an_editor() {
    let mut w = World::new();
    assert!(w.bin(Scope::Spec, true, Who::User(w.root), false).is_err());
    // nor can the last be taken out of the tenant
    let solo = w.user(Role::Member);
    let new = NewSpec {
        id: ShortId::new(),
        name: "Solo".to_string(),
        access: Access::Private,
    };
    apply(
        &mut w.tenant,
        solo,
        TenantUpdateType::Spec(SpecTenantUpdate::Add(new)),
    )
    .unwrap();
    let removed = apply(
        &mut w.tenant,
        w.root,
        TenantUpdateType::User(Crud::Remove(solo)),
    );
    assert!(removed.is_err());
}

#[test]
fn a_group_in_a_bin_counts_its_people_and_stays_while_it_does() {
    let mut w = World::new();
    let member = w.user(Role::Member);
    let group = Uuid::new_v4();
    let new = NewTenantUserGroup {
        id: group,
        name: "Team".to_string(),
        parent: None,
        users: [member].into(),
    };
    apply(
        &mut w.tenant,
        w.root,
        TenantUpdateType::UserGroup(Crud::Add(new)),
    )
    .unwrap();
    w.bin(Scope::Spec, true, Who::Group(group), true).unwrap();
    assert!(w.tenant.visible_specs(&member).contains(&w.spec));
    w.send(member, SpecUpdate::Rename("Team spec".to_string()))
        .unwrap();
    let removed = apply(
        &mut w.tenant,
        w.root,
        TenantUpdateType::UserGroup(Crud::Remove(group)),
    );
    assert!(removed.is_err());
}

#[test]
fn specs_and_their_favourites_are_left_out_of_what_others_are_sent() {
    let mut w = World::new();
    let member = w.user(Role::Member);
    apply(
        &mut w.tenant,
        w.root,
        TenantUpdateType::SpecFavourite(w.spec, true),
    )
    .unwrap();
    assert!(
        apply(
            &mut w.tenant,
            member,
            TenantUpdateType::SpecFavourite(w.spec, true)
        )
        .is_err()
    );
    let theirs = w.tenant.visible_to(&member);
    assert!(theirs.specs().is_empty());
    assert!(theirs.users()[&w.root].spec_favourites().is_empty());
    let mine = w.tenant.visible_to(&w.root);
    assert!(mine.users()[&w.root].spec_favourites().contains(&w.spec));
}

#[test]
fn only_admins_set_the_tenant_s_descriptors() {
    let mut w = World::new();
    let member = w.user(Role::Member);
    let add = |d: &str| TenantUpdateType::Descriptor(d.to_string(), true);
    assert!(apply(&mut w.tenant, member, add("Responsible")).is_err());
    apply(&mut w.tenant, w.root, add(" Responsible ")).unwrap();
    assert!(w.tenant.descriptors().contains("Responsible"));
    // anyone editing some of a spec pins its own
    w.send(w.root, SpecUpdate::Pin("Verifier".to_string(), true))
        .unwrap();
    assert!(w.tenant.specs()[&w.spec].descriptors().contains("Verifier"));
}
// }}}

// history {{{
#[test]
fn every_change_to_a_spec_is_recorded_field_by_field_and_chained() {
    let mut w = World::new();
    let store = Store::open_in_memory().unwrap();
    store.create(&w.tenant).unwrap();
    let mut seq = 0;
    let mut send = |tenant: &mut Tenant, update: TenantUpdateType| {
        let staged = tenant.stage(time(), w.root, update);
        seq = store.commit(tenant, seq, staged).unwrap();
    };
    let new = NewLevel {
        id: Uuid::nil(),
        name: "System".to_string(),
        prefix: "SYS".to_string(),
        after: None,
    };
    send(
        &mut w.tenant,
        to_spec(w.spec, SpecUpdate::Level(Crud::Add(new))),
    );
    // staging gives it its id
    let level = w.tenant.specs()[&w.spec].levels()[0].id();
    let new = NewRequirement {
        id: Uuid::nil(),
        document: String::new(),
        statement: "The rover shall drive".to_string(),
        place: Place { level, group: None },
        after: None,
    };
    send(
        &mut w.tenant,
        to_spec(w.spec, SpecUpdate::Requirement(Crud::Add(new))),
    );
    let req = *w.tenant.specs()[&w.spec]
        .requirements()
        .keys()
        .next()
        .unwrap();
    let edit = RequirementPatch {
        id: req,
        statement: Some("The rover shall drive at 0.1 m/s".to_string()),
        ..Default::default()
    };
    send(
        &mut w.tenant,
        to_spec(w.spec, SpecUpdate::Requirement(Crud::Update(edit))),
    );
    // something that changes no spec adds nothing
    send(&mut w.tenant, TenantUpdateType::Rename("Other".to_string()));
    let history = store.spec_history(&w.spec).unwrap();
    assert_eq!(history.len(), 3);
    let last = &history[2].entry;
    assert_eq!(last.actor, w.root);
    let change = &last.changes[0];
    assert_eq!(
        (change.kind, change.op, change.id),
        (Kind::Requirement, Op::Changed, Some(req))
    );
    assert_eq!(change.fields.len(), 1);
    assert_eq!(change.fields[0].name, "statement");
    assert_eq!(
        change.fields[0].before.as_ref().and_then(|v| v.as_str()),
        Some("The rover shall drive")
    );
    assert_eq!(store.verify_history().unwrap(), Ok(()));
    assert_eq!(store.history_head().unwrap(), history[2].hash);
}
// }}}

// blocks and satisfaction {{{
fn people(who: Option<Uuid>) -> Block {
    Block {
        id: Uuid::new_v4(),
        name: "People".to_string(),
        kind: BlockKind::People(vec![Person {
            who,
            descriptor: "Responsible".to_string(),
        }]),
    }
}

fn info(w: &mut World, id: Uuid, blocks: Vec<Block>) -> PlinkoResult<()> {
    let patch = RequirementPatch {
        id,
        info: Some(blocks),
        ..Default::default()
    };
    w.send(w.root, SpecUpdate::Requirement(Crud::Update(patch)))
}

#[test]
fn a_requirement_is_satisfied_by_its_own_rule_or_its_group_s() {
    let mut w = World::new();
    let top = w.level("Mission", "MIS");
    let low = w.level("System", "SYS");
    let group = w.group(low, None, "Mobility");
    let parent = w.requirement(top, None, "Cross the crater");
    let a = w.requirement(low, Some(group), "Climb");
    let b = w.requirement(low, Some(group), "Turn");
    let dropped = w.requirement(low, None, "Hover");
    w.link(
        parent,
        vec![Member::Group(group), Member::Requirement(dropped)],
    )
    .unwrap();
    w.send(w.root, SpecUpdate::State(dropped, State::Dropped))
        .unwrap();
    let of = |w: &World, id| w.tenant.specs()[&w.spec].satisfaction()[&id];
    // by default only its own state counts, but what is below shows, leaving out what is dropped
    assert!(!of(&w, parent).satisfied);
    assert_eq!(of(&w, parent).below, (0, 2));
    w.send(w.root, SpecUpdate::State(a, State::Completed))
        .unwrap();
    assert_eq!(of(&w, parent).below, (1, 2));
    // by what is below
    let rules = |satisfaction| LevelPatch {
        id: top,
        rules: Some(Rules {
            satisfaction,
            lock_baselined: false,
        }),
        ..Default::default()
    };
    w.send(w.root, SpecUpdate::Level(Crud::Update(rules(Rule::Below))))
        .unwrap();
    assert!(!of(&w, parent).satisfied);
    w.send(w.root, SpecUpdate::State(b, State::Completed))
        .unwrap();
    assert!(of(&w, parent).satisfied);
    // by both, and then by a group's own rule
    w.send(w.root, SpecUpdate::Level(Crud::Update(rules(Rule::Both))))
        .unwrap();
    assert!(!of(&w, parent).satisfied);
    let own = GroupPatch {
        id: group,
        rules: Some(Overrides {
            satisfaction: Some(Rule::Both),
            lock_baselined: None,
        }),
        ..Default::default()
    };
    w.send(w.root, SpecUpdate::Group(Crud::Update(own)))
        .unwrap();
    assert_eq!(of(&w, a).rule, Rule::Both);
    // nothing below, so its own completion is what counts
    assert!(of(&w, a).satisfied);
}

#[test]
fn blocks_list_only_who_sees_the_spec_and_they_become_placeholders_when_they_stop() {
    let mut w = World::new();
    let level = w.level("Mission", "MIS");
    let id = w.requirement(level, None, "Cross the crater");
    let member = w.user(Role::Member);
    assert!(info(&mut w, id, vec![people(Some(member))]).is_err());
    w.bin(Scope::Spec, false, Who::User(member), true).unwrap();
    info(&mut w, id, vec![people(Some(member))]).unwrap();
    // evidence is set by itself
    w.send(w.root, SpecUpdate::Evidence(id, vec![people(Some(member))]))
        .unwrap();
    w.bin(Scope::Spec, false, Who::User(member), false).unwrap();
    let requirement = &w.tenant.specs()[&w.spec].requirements()[&id];
    for blocks in [requirement.info(), requirement.evidence()] {
        let BlockKind::People(people) = &blocks[0].kind else {
            panic!("a list of people");
        };
        assert_eq!(people[0].who, None);
    }
    // a link goes to the web
    let link = Block {
        id: Uuid::new_v4(),
        name: "Links".to_string(),
        kind: BlockKind::Links(vec![WebLink {
            label: "Drawing".to_string(),
            url: "javascript:alert(1)".to_string(),
        }]),
    };
    assert!(info(&mut w, id, vec![link]).is_err());
}

#[test]
fn work_must_be_in_a_plan_and_goes_when_its_item_does() {
    let mut w = World::new();
    let level = w.level("Mission", "MIS");
    let id = w.requirement(level, None, "Cross the crater");
    let plan = ShortId::new();
    let new = NewPlan {
        public: false,
        id: plan,
        name: "Build".to_string(),
    };
    apply(
        &mut w.tenant,
        w.root,
        TenantUpdateType::Plan(PlanTenantUpdate::Add(new)),
    )
    .unwrap();
    let task = Uuid::new_v4();
    let new = NewTask {
        id: task,
        name: "Wheels".to_string(),
        parent: Parent::Plan,
    };
    let in_plan = |update| TenantUpdateType::Plan(PlanTenantUpdate::Update(plan, Box::new(update)));
    apply(
        &mut w.tenant,
        w.root,
        in_plan(PlanUpdate::Task(Crud::Add(new))),
    )
    .unwrap();
    let work = |node| Block {
        id: Uuid::new_v4(),
        name: "Work".to_string(),
        kind: BlockKind::Work(vec![Work { plan, node }]),
    };
    assert!(info(&mut w, id, vec![work(Uuid::new_v4())]).is_err());
    info(&mut w, id, vec![work(task)]).unwrap();
    assert_eq!(w.tenant.specs()[&w.spec].work().count(), 1);
    apply(
        &mut w.tenant,
        w.root,
        in_plan(PlanUpdate::Task(Crud::Remove(task))),
    )
    .unwrap();
    assert_eq!(w.tenant.specs()[&w.spec].work().count(), 0);
}
// }}}

// the timeline {{{
fn event(
    w: &mut World,
    name: &str,
    after: Option<Uuid>,
    amends: Option<Uuid>,
) -> PlinkoResult<Uuid> {
    let id = Uuid::new_v4();
    let new = NewEvent {
        id,
        name: name.to_string(),
        icon: String::new(),
        after,
        amends,
    };
    w.send(w.root, SpecUpdate::Event(EventUpdate::Add(new)))?;
    Ok(id)
}

fn item(w: &mut World, event: Uuid, kind: ReviewKind) -> Uuid {
    let id = Uuid::new_v4();
    let new = NewReviewItem { id, kind };
    w.send(
        w.root,
        SpecUpdate::Event(EventUpdate::Item(event, Crud::Add(new))),
    )
    .unwrap();
    id
}

fn decide(w: &mut World, event: Uuid, item: Uuid, decision: Decision) {
    let patch = ReviewPatch {
        id: item,
        decision: Some(Some(decision)),
        ..Default::default()
    };
    w.send(
        w.root,
        SpecUpdate::Event(EventUpdate::Item(event, Crud::Update(patch))),
    )
    .unwrap();
}

fn complete(w: &mut World, id: Uuid) -> PlinkoResult<()> {
    let update = EventUpdate::Complete {
        id,
        head: vec![1, 2, 3],
    };
    w.send(w.root, SpecUpdate::Event(update))
}

#[test]
fn events_complete_in_order_once_every_item_is_decided() {
    let mut w = World::new();
    let level = w.level("Mission", "MIS");
    let srr = event(&mut w, "SRR", None, None).unwrap();
    let pdr = event(&mut w, "PDR", Some(srr), None).unwrap();
    let check = item(&mut w, srr, ReviewKind::Satisfied(Checked::Level(level)));
    assert!(
        complete(&mut w, pdr).is_err(),
        "an earlier event is still open"
    );
    assert!(complete(&mut w, srr).is_err(), "an item is undecided");
    // the review may pass a check that is not met
    decide(&mut w, srr, check, Decision::Accept);
    // a sign off can be taken back while the event is open
    w.send(w.root, SpecUpdate::Event(EventUpdate::Sign(srr)))
        .unwrap();
    w.send(w.root, SpecUpdate::Event(EventUpdate::Unsign(srr)))
        .unwrap();
    assert!(
        w.tenant.specs()[&w.spec]
            .event(srr)
            .unwrap()
            .signoffs()
            .is_empty()
    );
    w.send(w.root, SpecUpdate::Event(EventUpdate::Sign(srr)))
        .unwrap();
    complete(&mut w, srr).unwrap();
    let spec = &w.tenant.specs()[&w.spec];
    let done = spec.event(srr).unwrap();
    assert_eq!(done.completed().unwrap().head, vec![1, 2, 3]);
    assert_eq!(done.signoffs().len(), 1);
    // and once completed, the sign off is kept
    assert!(
        w.send(w.root, SpecUpdate::Event(EventUpdate::Unsign(srr)))
            .is_err()
    );
    // a completed event keeps its place and is changed no more
    let moved = EventPatch {
        id: srr,
        after: Some(Some(pdr)),
        ..Default::default()
    };
    assert!(
        w.send(w.root, SpecUpdate::Event(EventUpdate::Update(moved)))
            .is_err()
    );
    assert!(
        w.send(w.root, SpecUpdate::Event(EventUpdate::Remove(srr)))
            .is_err()
    );
    // nothing open goes before it
    assert!(event(&mut w, "Early", None, None).is_ok());
    let order: Vec<&str> = w.tenant.specs()[&w.spec]
        .events()
        .iter()
        .map(|e| e.name())
        .collect();
    assert_eq!(order, vec!["SRR", "Early", "PDR"]);
}

#[test]
fn only_the_latest_completed_event_is_amended_just_after_it() {
    let mut w = World::new();
    let a = event(&mut w, "A", None, None).unwrap();
    let b = event(&mut w, "B", Some(a), None).unwrap();
    event(&mut w, "C", Some(b), None).unwrap();
    complete(&mut w, a).unwrap();
    complete(&mut w, b).unwrap();
    assert!(event(&mut w, "A amended", None, Some(a)).is_err());
    event(&mut w, "B amended", None, Some(b)).unwrap();
    let order: Vec<&str> = w.tenant.specs()[&w.spec]
        .events()
        .iter()
        .map(|e| e.name())
        .collect();
    assert_eq!(order, vec!["A", "B", "B amended", "C"]);
}

#[test]
fn a_frozen_scope_with_a_lock_changes_only_through_an_event() {
    let mut w = World::new();
    let level = w.level("Mission", "MIS");
    let group = w.group(level, None, "Mobility");
    let id = w.requirement(level, Some(group), "Cross the crater");
    let outside = w.requirement(level, None, "Send pictures");
    let cdr = event(&mut w, "CDR", None, None).unwrap();
    let freeze = item(&mut w, cdr, ReviewKind::Baseline(Frozen::Group(group)));
    decide(&mut w, cdr, freeze, Decision::Accept);
    complete(&mut w, cdr).unwrap();
    let spec = &w.tenant.specs()[&w.spec];
    assert_eq!(spec.baselined(id).unwrap().statement(), "Cross the crater");
    assert!(spec.baselined(outside).is_none());
    // without the lock, an edit is made and shows against the baseline
    let edit = |w: &mut World, id, text: &str| {
        let patch = RequirementPatch {
            id,
            statement: Some(text.to_string()),
            ..Default::default()
        };
        w.send(w.root, SpecUpdate::Requirement(Crud::Update(patch)))
    };
    edit(&mut w, id, "Cross any crater").unwrap();
    let lock = GroupPatch {
        id: group,
        rules: Some(Overrides {
            satisfaction: None,
            lock_baselined: Some(true),
        }),
        ..Default::default()
    };
    w.send(w.root, SpecUpdate::Group(Crud::Update(lock)))
        .unwrap();
    assert!(edit(&mut w, id, "Cross no crater").is_err());
    assert!(
        w.send(w.root, SpecUpdate::Requirement(Crud::Remove(id)))
            .is_err()
    );
    let out = SpecUpdate::Move {
        items: vec![Member::Requirement(id)],
        to: Place { level, group: None },
        after: None,
    };
    assert!(w.send(w.root, out).is_err());
    // completing is not locked, nor is what is outside the scope
    w.send(w.root, SpecUpdate::State(id, State::Completed))
        .unwrap();
    edit(&mut w, outside, "Send pictures home").unwrap();
}
// }}}

// edit targets {{{
fn stage(w: &mut World, event: Uuid, update: SpecUpdate) -> PlinkoResult<Uuid> {
    let id = Uuid::new_v4();
    let update = EventUpdate::Stage {
        event,
        id,
        update: Box::new(update),
    };
    w.send(w.root, SpecUpdate::Event(update))?;
    Ok(id)
}

fn restate(id: Uuid, text: &str) -> SpecUpdate {
    SpecUpdate::Requirement(Crud::Update(RequirementPatch {
        id,
        statement: Some(text.to_string()),
        ..Default::default()
    }))
}

fn decide_change(w: &mut World, event: Uuid, change: Uuid, decision: Decision) {
    let item = w.tenant.specs()[&w.spec]
        .event(event)
        .unwrap()
        .items()
        .iter()
        .find(|i| i.kind == ReviewKind::Change(change))
        .unwrap()
        .id;
    decide(w, event, item, decision);
}

#[test]
fn a_staged_edit_waits_for_its_event_with_its_key_kept() {
    let mut w = World::new();
    let level = w.level("Mission", "MIS");
    let crater = w.requirement(level, None, "Cross the crater");
    let cdr = event(&mut w, "CDR", None, None).unwrap();
    let edit = stage(&mut w, cdr, restate(crater, "Cross any crater")).unwrap();
    let added = Uuid::new_v4();
    let new = NewRequirement {
        id: added,
        statement: "Climb the ridge".to_string(),
        document: String::new(),
        place: Place { level, group: None },
        after: None,
    };
    let add = stage(&mut w, cdr, SpecUpdate::Requirement(Crud::Add(new))).unwrap();
    let spec = &w.tenant.specs()[&w.spec];
    assert_eq!(spec.requirements()[&crater].statement(), "Cross the crater");
    assert!(!spec.requirements().contains_key(&added));
    let ahead = spec.projected(Some(cdr)).spec;
    assert_eq!(
        ahead.requirements()[&crater].statement(),
        "Cross any crater"
    );
    assert_eq!(ahead.requirements()[&added].key(), "MIS-2");
    // the staged key is kept from what is made at once
    let now = w.requirement(level, None, "Send pictures");
    assert_eq!(
        w.tenant.specs()[&w.spec].requirements()[&now].key(),
        "MIS-3"
    );
    decide_change(&mut w, cdr, edit, Decision::Reject);
    decide_change(&mut w, cdr, add, Decision::Accept);
    complete(&mut w, cdr).unwrap();
    let spec = &w.tenant.specs()[&w.spec];
    assert_eq!(spec.requirements()[&crater].statement(), "Cross the crater");
    assert_eq!(spec.requirements()[&added].key(), "MIS-2");
    let outcomes: Vec<_> = spec
        .event(cdr)
        .unwrap()
        .staged()
        .iter()
        .map(|s| s.outcome)
        .collect();
    assert_eq!(outcomes, vec![Some(Outcome::Rejected), Some(Outcome::Made)]);
    // the spec as the event left it is kept to compare with
    let then = spec.at_event(cdr).unwrap();
    assert!(then.requirements().contains_key(&added));
    let marks = compare(&then, spec);
    assert_eq!(
        marks.get(&Member::Requirement(now)),
        None,
        "made before the event"
    );
}

#[test]
fn a_change_that_meets_another_warns_and_a_deletion_wins() {
    let mut w = World::new();
    let level = w.level("Mission", "MIS");
    let crater = w.requirement(level, None, "Cross the crater");
    let pdr = event(&mut w, "PDR", None, None).unwrap();
    let cdr = event(&mut w, "CDR", Some(pdr), None).unwrap();
    let later = stage(&mut w, cdr, restate(crater, "Cross any crater")).unwrap();
    // an edit at once meets the staged one
    w.send(w.root, restate(crater, "Cross the big crater"))
        .unwrap();
    let projection = w.tenant.specs()[&w.spec].projected(None);
    assert_eq!(projection.met, vec![(later, Member::Requirement(crater))]);
    assert!(projection.lost.is_empty());
    // an earlier event deletes it: the later edit can no longer be made
    stage(&mut w, pdr, SpecUpdate::Requirement(Crud::Remove(crater))).unwrap();
    let projection = w.tenant.specs()[&w.spec].projected(None);
    assert_eq!(projection.lost, vec![later]);
    assert!(!projection.spec.requirements().contains_key(&crater));
    let marks = compare(&w.tenant.specs()[&w.spec], &projection.spec);
    assert_eq!(
        marks.get(&Member::Requirement(crater)),
        Some(&Mark::Removed)
    );
    // staging on what an earlier event deletes is refused
    assert!(stage(&mut w, cdr, restate(crater, "Again")).is_err());
}

#[test]
fn what_is_locked_changes_through_a_staged_edit() {
    let mut w = World::new();
    let level = w.level("Mission", "MIS");
    let group = w.group(level, None, "Mobility");
    let crater = w.requirement(level, Some(group), "Cross the crater");
    let srr = event(&mut w, "SRR", None, None).unwrap();
    let freeze = item(&mut w, srr, ReviewKind::Baseline(Frozen::Group(group)));
    decide(&mut w, srr, freeze, Decision::Accept);
    complete(&mut w, srr).unwrap();
    let lock = GroupPatch {
        id: group,
        rules: Some(Overrides {
            satisfaction: None,
            lock_baselined: Some(true),
        }),
        ..Default::default()
    };
    w.send(w.root, SpecUpdate::Group(Crud::Update(lock)))
        .unwrap();
    assert!(w.send(w.root, restate(crater, "Cross any crater")).is_err());
    let cdr = event(&mut w, "CDR", None, None).unwrap();
    let edit = stage(&mut w, cdr, restate(crater, "Cross any crater")).unwrap();
    // settings are not staged
    assert!(stage(&mut w, cdr, SpecUpdate::Rename("Other".to_string())).is_err());
    decide_change(&mut w, cdr, edit, Decision::Accept);
    complete(&mut w, cdr).unwrap();
    let spec = &w.tenant.specs()[&w.spec];
    assert_eq!(spec.requirements()[&crater].statement(), "Cross any crater");
    let marks = compare(&spec.at_event(srr).unwrap(), spec);
    assert_eq!(
        marks.get(&Member::Requirement(crater)),
        Some(&Mark::Changed(vec!["statement"]))
    );
}
// }}}

#[test]
fn every_copy_of_a_spec_stages_an_edit_alike() {
    let mut w = World::new();
    let level = w.level("Mission", "MIS");
    let crater = w.requirement(level, None, "Cross the crater");
    let cdr = event(&mut w, "CDR", None, None).unwrap();
    // the server and each client apply the same update to their own copy
    let mut other = w.tenant.clone();
    let update = to_spec(
        w.spec,
        SpecUpdate::Event(EventUpdate::Stage {
            event: cdr,
            id: Uuid::new_v4(),
            update: Box::new(restate(crater, "Cross any crater")),
        }),
    );
    apply(&mut w.tenant, w.root, update.clone()).unwrap();
    apply(&mut other, w.root, update).unwrap();
    assert_eq!(w.tenant.specs()[&w.spec], other.specs()[&w.spec]);
}
