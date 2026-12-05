//! The Rover example: a tenant with every part of the app in use, to try it out or show it.
//!
//! It is made the way a team would have made it, as updates logged over the six weeks before
//! today, so its history, baselines and schedule are all real: a spec of three levels whose
//! reviews are partly done, and two plans whose milestones wait on those reviews.

// modules {{{
use chrono::{DateTime, Days, NaiveDate, Utc};
use uuid::Uuid;

use crate::{
    availability::workload::Workload,
    common::{crud::Crud, dates::TimeConstraint, error::PlinkoResult, short_id::ShortId},
    multitenancy::{
        tenant::Tenant,
        tenant_update::{PlanTenantUpdate, TenantUpdate, TenantUpdateType},
        user::{NewTenantLoginUser, Role, TenantLoginUser, TenantLoginUserPatch},
        user_group::NewTenantUserGroup,
    },
    planner::{
        items::{
            dependency::PlanNode,
            milestone::{self, MilestonePatch, NewMilestone, SharedFrom, Tie},
            parent::Parent,
            task::{Allocation, Collection, NewTask, PersistentState, Status, TaskPatch, Worker},
            task_group::NewTaskGroup,
        },
        plan::NewPlan,
        plan_update::PlanUpdate,
        resources::{
            data_block::{BlockContent, Link, NewDataBlock, TodoItem},
            tag::NewTag,
            target::NewTarget,
            user::NewPlanUser,
        },
    },
    requirements::{
        block::{Block, BlockKind, Person, WebLink, Work},
        spec::{Access, Member, Overrides, Place, Rule, Rules, State, Who},
        timeline::{
            Checked, Decision, EventPatch, EventUpdate, Frozen, NewEvent, NewReviewItem,
            ReviewKind, ReviewPatch,
        },
        update::{
            GroupPatch, LevelPatch, NewGroup, NewLevel, NewRequirement, NewSpec, RequirementPatch,
            Scope, SpecTenantUpdate, SpecUpdate,
        },
    },
    scheduler,
    store::Store,
};
// }}}

/// How many days before today the example starts
const START: u64 = 42;

/// Makes the Rover example in an empty store, with `admin` as its first admin. The others in it
/// log in with the same password, at `<first name>@rover.example`.
pub fn rover(
    store: &Store,
    name: String,
    admin: TenantLoginUser,
    password: &str,
    today: NaiveDate,
) -> PlinkoResult<()> {
    let first = today - Days::new(START);
    let root = *admin.id();
    let tenant = Tenant::new_with_login(ShortId::new(), name, first, admin);
    store.create(&tenant)?;
    store.set_password(root, password)?;
    let mut b = Build {
        store,
        tenant,
        seq: 0,
        root,
        today,
        day: first,
        minute: 0,
    };
    let people = b.people(password)?;
    let spec = b.spec(&people)?;
    let plans = b.plans(&people, &spec)?;
    b.history(&people, spec, &plans)
}

// Build {{{
struct Build<'a> {
    store: &'a Store,
    tenant: Tenant,
    seq: u64,
    root: Uuid,
    /// The real today, which the example ends on
    today: NaiveDate,
    /// The tenant's today as the example is made
    day: NaiveDate,
    /// Minutes into the working day, so each update has a time of its own
    minute: i64,
}

struct People {
    ada: Uuid,
    ben: Uuid,
    chiara: Uuid,
    dev: Uuid,
    elena: Uuid,
    farid: Uuid,
    hardware: Uuid,
    software: Uuid,
    electrical: Uuid,
}

struct SpecIds {
    id: ShortId,
    mission: Uuid,
    system: Uuid,
    subsystem: Uuid,
    mobility: Uuid,
    power: Uuid,
    wheels: Uuid,
    software: Uuid,
    srr: Uuid,
    pdr: Uuid,
    cdr: Uuid,
    trr: Uuid,
    delivery: Uuid,
    /// Requirements by a short name of their own
    r: std::collections::HashMap<&'static str, Uuid>,
}

struct Plans {
    build: ShortId,
    /// Milestones of the build plan tied to the reviews done
    srr: Uuid,
    pdr: Uuid,
    /// Tasks by a short name of their own
    t: std::collections::HashMap<&'static str, (ShortId, Uuid)>,
}

impl Build<'_> {
    fn time(&mut self) -> DateTime<Utc> {
        self.minute += 3;
        let start = self
            .day
            .and_hms_opt(9, 0, 0)
            .expect("nine is an hour")
            .and_utc();
        start + chrono::Duration::minutes(self.minute)
    }

    /// Commits an update as the server would, but keeping its ids
    fn send(&mut self, actor: Uuid, mut update_type: TenantUpdateType) -> PlinkoResult<()> {
        if let TenantUpdateType::Spec(SpecTenantUpdate::Update(_, update)) = &mut update_type
            && let SpecUpdate::Event(EventUpdate::Complete { head, .. }) = &mut **update
        {
            *head = self.store.history_head()?;
        }
        self.tenant.fill_defaults(&mut update_type);
        let update = TenantUpdate {
            via: crate::multitenancy::tenant_update::Via::default(),
            time: self.time(),
            actor,
            update_type,
        };
        self.seq = self.store.commit(&mut self.tenant, self.seq, update)?;
        Ok(())
    }

    fn admin(&mut self, update: TenantUpdateType) -> PlinkoResult<()> {
        self.send(self.root, update)
    }

    /// Moves on to `days` after the start, scheduled as the server would for the new day
    fn on(&mut self, days: u64) -> PlinkoResult<()> {
        let day = (self.today - Days::new(START) + Days::new(days)).min(self.today);
        if day > self.day {
            self.day = day;
            self.minute = 0;
            self.admin(TenantUpdateType::SetToday(day))?;
        }
        scheduler::schedule(&mut self.tenant);
        Ok(())
    }

    fn after(&self, days: u64) -> NaiveDate {
        self.today + Days::new(days)
    }

    fn ago(&self, days: u64) -> NaiveDate {
        self.today - Days::new(days)
    }
}
// }}}

// people {{{
impl Build<'_> {
    fn people(&mut self, password: &str) -> PlinkoResult<People> {
        let person = |b: &mut Self, name: &str| -> PlinkoResult<Uuid> {
            let id = Uuid::new_v4();
            let first = name.split(' ').next().unwrap_or(name).to_lowercase();
            let new = NewTenantLoginUser {
                id,
                name: name.to_string(),
                email: format!("{first}@rover.example"),
                role: Role::Member,
            };
            b.admin(TenantUpdateType::User(Crud::Add(new)))?;
            b.store.set_password(id, password)?;
            Ok(id)
        };
        let ada = person(self, "Ada Okafor")?;
        let ben = person(self, "Ben Hartley")?;
        let chiara = person(self, "Chiara Rossi")?;
        let dev = person(self, "Dev Patel")?;
        let elena = person(self, "Elena Vasquez")?;
        let farid = person(self, "Farid Haddad")?;
        let group = |b: &mut Self, name: &str, parent, users: &[Uuid]| -> PlinkoResult<Uuid> {
            let id = Uuid::new_v4();
            let new = NewTenantUserGroup {
                id,
                name: name.to_string(),
                parent,
                users: users.iter().copied().collect(),
            };
            b.admin(TenantUpdateType::UserGroup(Crud::Add(new)))?;
            Ok(id)
        };
        let engineering = group(self, "Engineering", None, &[ada, elena])?;
        let hardware = group(self, "Hardware", Some(engineering), &[ben, chiara, farid])?;
        let software = group(self, "Software", Some(engineering), &[dev])?;
        let tag = |b: &mut Self, name: &str, who: &[Uuid]| -> PlinkoResult<Uuid> {
            let id = Uuid::new_v4();
            let new = NewTag {
                id,
                name: name.to_string(),
            };
            b.admin(TenantUpdateType::Tag(Crud::Add(new)))?;
            for person in who {
                let patch = TenantLoginUserPatch {
                    id: *person,
                    tags: Some([id].into()),
                    ..Default::default()
                };
                b.admin(TenantUpdateType::User(Crud::Update(patch)))?;
            }
            Ok(id)
        };
        let electrical = tag(self, "Electrical", &[chiara, farid])?;
        tag(self, "Test", &[elena])?;
        for descriptor in ["Responsible", "Reviewer", "Verified by"] {
            self.admin(TenantUpdateType::Descriptor(descriptor.to_string(), true))?;
        }
        Ok(People {
            ada,
            ben,
            chiara,
            dev,
            elena,
            farid,
            hardware,
            software,
            electrical,
        })
    }
}
// }}}

// the spec {{{
const DESCRIPTION: &str = "\
The requirements of a six-wheeled rover that explores a crater for 90 sols and sends back what \
it finds.

- **Mission** says what the rover is for, and is locked once baselined: it changes only through \
a review.
- **System** says what the rover as a whole does to meet it.
- **Subsystem** is what each part does, and what the plans build and test.";

fn to_spec(spec: ShortId, update: SpecUpdate) -> TenantUpdateType {
    TenantUpdateType::Spec(SpecTenantUpdate::Update(spec, Box::new(update)))
}

fn people_block(name: &str, who: &[(Uuid, &str)]) -> Block {
    let people = who.iter().map(|(who, descriptor)| Person {
        who: Some(*who),
        descriptor: descriptor.to_string(),
    });
    Block {
        id: Uuid::new_v4(),
        name: name.to_string(),
        kind: BlockKind::People(people.collect()),
    }
}

fn links_block(name: &str, links: &[(&str, &str)]) -> Block {
    let links = links.iter().map(|(label, url)| WebLink {
        label: label.to_string(),
        url: url.to_string(),
    });
    Block {
        id: Uuid::new_v4(),
        name: name.to_string(),
        kind: BlockKind::Links(links.collect()),
    }
}

fn document_block(name: &str, text: &str) -> Block {
    Block {
        id: Uuid::new_v4(),
        name: name.to_string(),
        kind: BlockKind::Document(text.to_string()),
    }
}

impl Build<'_> {
    fn to(&mut self, spec: ShortId, actor: Uuid, update: SpecUpdate) -> PlinkoResult<()> {
        self.send(actor, to_spec(spec, update))
    }

    fn level(&mut self, s: ShortId, name: &str, prefix: &str, rules: Rules) -> PlinkoResult<Uuid> {
        let id = Uuid::new_v4();
        let after = self.tenant.specs()[&s].levels().last().map(|l| l.id());
        let new = NewLevel {
            id,
            name: name.to_string(),
            prefix: prefix.to_string(),
            after,
        };
        self.to(s, self.root, SpecUpdate::Level(Crud::Add(new)))?;
        let patch = LevelPatch {
            id,
            rules: Some(rules),
            ..Default::default()
        };
        self.to(s, self.root, SpecUpdate::Level(Crud::Update(patch)))?;
        Ok(id)
    }

    fn group(
        &mut self,
        s: ShortId,
        level: Uuid,
        group: Option<Uuid>,
        name: &str,
    ) -> PlinkoResult<Uuid> {
        let id = Uuid::new_v4();
        let after = self.last_in(s, Place { level, group });
        let new = NewGroup {
            id,
            name: name.to_string(),
            place: Place { level, group },
            after,
        };
        self.to(s, self.root, SpecUpdate::Group(Crud::Add(new)))?;
        Ok(id)
    }

    /// The last item in a place, to add after so items keep the order they are made in
    fn last_in(&self, s: ShortId, place: Place) -> Option<Member> {
        self.tenant.specs()[&s].members_of(place).last().copied()
    }

    fn requirement(
        &mut self,
        s: ShortId,
        actor: Uuid,
        level: Uuid,
        group: Option<Uuid>,
        statement: &str,
    ) -> PlinkoResult<Uuid> {
        let id = Uuid::new_v4();
        let place = Place { level, group };
        let new = NewRequirement {
            id,
            statement: statement.to_string(),
            document: String::new(),
            place,
            after: self.last_in(s, place),
        };
        self.to(s, actor, SpecUpdate::Requirement(Crud::Add(new)))?;
        Ok(id)
    }

    fn patch(&mut self, s: ShortId, actor: Uuid, patch: RequirementPatch) -> PlinkoResult<()> {
        self.to(s, actor, SpecUpdate::Requirement(Crud::Update(patch)))
    }

    fn event(
        &mut self,
        s: ShortId,
        name: &str,
        icon: &str,
        after: Option<Uuid>,
        target: NaiveDate,
        notes: &str,
    ) -> PlinkoResult<Uuid> {
        let id = Uuid::new_v4();
        let new = NewEvent {
            id,
            name: name.to_string(),
            icon: icon.to_string(),
            after,
            amends: None,
        };
        self.to(s, self.root, SpecUpdate::Event(EventUpdate::Add(new)))?;
        let patch = EventPatch {
            id,
            target: Some(Some(target)),
            notes: Some(notes.to_string()),
            ..Default::default()
        };
        self.to(s, self.root, SpecUpdate::Event(EventUpdate::Update(patch)))?;
        Ok(id)
    }

    fn item(&mut self, s: ShortId, event: Uuid, kind: ReviewKind) -> PlinkoResult<Uuid> {
        let id = Uuid::new_v4();
        let new = NewReviewItem { id, kind };
        let update = EventUpdate::Item(event, Crud::Add(new));
        self.to(s, self.root, SpecUpdate::Event(update))?;
        Ok(id)
    }

    fn decide(
        &mut self,
        s: ShortId,
        event: Uuid,
        item: Uuid,
        decision: Decision,
        note: &str,
    ) -> PlinkoResult<()> {
        let patch = ReviewPatch {
            id: item,
            decision: Some(Some(decision)),
            note: Some(note.to_string()),
        };
        let update = EventUpdate::Item(event, Crud::Update(patch));
        self.to(s, self.root, SpecUpdate::Event(update))
    }

    /// Keeps an edit on an event, and returns the review item it made
    fn stage(
        &mut self,
        s: ShortId,
        actor: Uuid,
        event: Uuid,
        update: SpecUpdate,
    ) -> PlinkoResult<Uuid> {
        let id = Uuid::new_v4();
        let staged = EventUpdate::Stage {
            event,
            id,
            update: Box::new(update),
        };
        self.to(s, actor, SpecUpdate::Event(staged))?;
        let event = self.tenant.specs()[&s].event(event).expect("it was made");
        let item = event
            .items()
            .iter()
            .find(|i| i.kind == ReviewKind::Change(id));
        Ok(item.expect("a staged edit is reviewed").id)
    }

    fn link(&mut self, s: ShortId, from: Uuid, to: Vec<Member>) -> PlinkoResult<()> {
        let patch = RequirementPatch {
            id: from,
            links: Some(to),
            ..Default::default()
        };
        self.patch(s, self.root, patch)
    }

    fn spec(&mut self, p: &People) -> PlinkoResult<SpecIds> {
        let s = ShortId::new();
        let new = NewSpec {
            id: s,
            name: "Rover".to_string(),
            access: Access::ReadOnly,
        };
        self.admin(TenantUpdateType::Spec(SpecTenantUpdate::Add(new)))?;
        self.to(s, self.root, SpecUpdate::Describe(DESCRIPTION.to_string()))?;
        self.admin(TenantUpdateType::SpecFavourite(s, true))?;
        let bin = |scope, who| SpecUpdate::Bin {
            scope,
            editors: true,
            who,
            present: true,
        };
        self.to(s, self.root, bin(Scope::Spec, Who::User(p.ada)))?;
        self.to(
            s,
            self.root,
            SpecUpdate::Pin("Verified by".to_string(), true),
        )?;

        let rules = |satisfaction, lock_baselined| Rules {
            satisfaction,
            lock_baselined,
        };
        let mission = self.level(s, "Mission", "MIS", rules(Rule::Below, true))?;
        let system = self.level(s, "System", "SYS", rules(Rule::Both, false))?;
        let subsystem = self.level(s, "Subsystem", "SUB", rules(Rule::Own, false))?;
        self.to(
            s,
            self.root,
            bin(Scope::Level(system), Who::Group(p.hardware)),
        )?;
        self.to(
            s,
            self.root,
            bin(Scope::Level(subsystem), Who::Group(p.hardware)),
        )?;
        self.to(
            s,
            self.root,
            bin(Scope::Level(subsystem), Who::Group(p.software)),
        )?;

        let events = [
            (
                "SRR",
                "review",
                "System Requirements Review: the mission and system requirements are agreed, \
                 and the mission level is baselined.",
            ),
            (
                "PDR",
                "review",
                "Preliminary Design Review: the design meets the system requirements on paper.",
            ),
            (
                "CDR",
                "baseline",
                "Critical Design Review: the design is ready to build, and the system level is \
                 baselined.",
            ),
            (
                "TRR",
                "flag",
                "Test Readiness Review: the built rover is ready for environmental testing.",
            ),
            ("Delivery", "star", "The rover is handed over for launch."),
        ];
        let targets = [
            self.ago(START - 7),
            self.ago(8),
            self.after(21),
            self.after(63),
            self.after(98),
        ];
        let mut ids = Vec::new();
        for ((name, icon, notes), target) in events.into_iter().zip(targets) {
            let after = ids.last().copied();
            ids.push(self.event(s, name, icon, after, target, notes)?);
        }
        let (srr, pdr, cdr, trr, delivery) = (ids[0], ids[1], ids[2], ids[3], ids[4]);
        let links = vec![WebLink {
            label: "NASA Systems Engineering Handbook".to_string(),
            url: "https://www.nasa.gov/reference/systems-engineering-handbook/".to_string(),
        }];
        let patch = EventPatch {
            id: srr,
            links: Some(links),
            ..Default::default()
        };
        self.to(s, self.root, SpecUpdate::Event(EventUpdate::Update(patch)))?;

        let mut r = std::collections::HashMap::new();
        let mission_reqs = [
            (
                "traverse",
                "The rover shall traverse 10 km of crater floor over the mission",
            ),
            (
                "images",
                "The rover shall return images of each sampling site to the ground",
            ),
            ("sols", "The rover shall operate on the surface for 90 sols"),
            (
                "samples",
                "The rover shall collect and cache 12 soil samples",
            ),
        ];
        for (key, statement) in mission_reqs {
            r.insert(key, self.requirement(s, p.ada, mission, None, statement)?);
        }
        let document = "The landing ellipse is 8 km across, and the science team wants at \
                        least three sites on the crater's floor. 10 km allows for detours \
                        around boulder fields.";
        let patch = RequirementPatch {
            id: r["traverse"],
            document: Some(document.to_string()),
            owner: Some(Some(p.ada)),
            ..Default::default()
        };
        self.patch(s, self.root, patch)?;

        let mobility = self.group(s, system, None, "Mobility")?;
        let power = self.group(s, system, None, "Power")?;
        let comms = self.group(s, system, None, "Communications")?;
        let sampling = self.group(s, system, None, "Sampling")?;
        let system_reqs = [
            (
                "speed",
                Some(mobility),
                "The rover shall drive at up to 0.1 m/s on level ground",
            ),
            (
                "slopes",
                Some(mobility),
                "The rover shall climb slopes of up to 25°",
            ),
            (
                "stop",
                Some(mobility),
                "The rover shall stop within 0.5 m when commanded",
            ),
            (
                "energy",
                Some(power),
                "The rover shall generate 900 Wh per sol at the start of the mission",
            ),
            (
                "night",
                Some(power),
                "The rover shall survive the night at −90 °C",
            ),
            (
                "downlink",
                Some(comms),
                "The rover shall send 250 Mbit to the orbiter each sol",
            ),
            (
                "commands",
                Some(comms),
                "The rover shall act on commands from the ground within 20 minutes of their sending",
            ),
            (
                "drill",
                Some(sampling),
                "The rover shall drill to a depth of 5 cm",
            ),
            (
                "seal",
                Some(sampling),
                "The rover shall seal each sample in a tube of its own",
            ),
            (
                "mass",
                None,
                "The rover shall have a mass of no more than 180 kg",
            ),
        ];
        for (key, group, statement) in system_reqs {
            r.insert(key, self.requirement(s, p.ada, system, group, statement)?);
        }
        let group = |g| Member::Group(g);
        let req = |k: &str| Member::Requirement(r[k]);
        self.link(s, r["traverse"], vec![group(mobility), req("energy")])?;
        self.link(s, r["images"], vec![group(comms)])?;
        self.link(s, r["sols"], vec![group(power)])?;
        self.link(s, r["samples"], vec![group(sampling)])?;
        let own = GroupPatch {
            id: power,
            rules: Some(Overrides {
                satisfaction: Some(Rule::Own),
                lock_baselined: None,
            }),
            ..Default::default()
        };
        self.to(s, self.root, SpecUpdate::Group(Crud::Update(own)))?;
        self.to(
            s,
            self.root,
            bin(Scope::Group(comms), Who::Group(p.software)),
        )?;

        Ok(SpecIds {
            id: s,
            mission,
            system,
            subsystem,
            mobility,
            power,
            wheels: Uuid::nil(),
            software: Uuid::nil(),
            srr,
            pdr,
            cdr,
            trr,
            delivery,
            r,
        })
    }

    /// The subsystem level, written once the system level is agreed
    fn subsystem(&mut self, p: &People, x: &mut SpecIds) -> PlinkoResult<()> {
        let s = x.id;
        let level = x.subsystem;
        x.wheels = self.group(s, level, None, "Wheels and suspension")?;
        let motors = self.group(s, level, Some(x.wheels), "Drive motors")?;
        let battery = self.group(s, level, None, "Battery and solar array")?;
        x.software = self.group(s, level, None, "Flight software")?;
        let reqs = [
            (
                "rocker",
                p.ben,
                Some(x.wheels),
                "The suspension shall keep all six wheels on the ground over 20 cm rocks",
            ),
            (
                "wheel",
                p.ben,
                Some(x.wheels),
                "Each wheel shall be 25 cm across with grousers 1 cm deep",
            ),
            (
                "torque",
                p.farid,
                Some(motors),
                "Each drive motor shall give 15 N·m of torque",
            ),
            (
                "cold",
                p.farid,
                Some(motors),
                "Each drive motor shall start at −70 °C without a heater",
            ),
            (
                "array",
                p.chiara,
                Some(battery),
                "The solar array shall have an area of at least 2.4 m²",
            ),
            (
                "cells",
                p.chiara,
                Some(battery),
                "The battery shall store 1.2 kWh at the end of the mission",
            ),
            (
                "heaters",
                p.chiara,
                Some(battery),
                "The heaters shall draw no more than 40 W",
            ),
            (
                "hazard",
                p.dev,
                Some(x.software),
                "The flight software shall halt the drive within 100 ms of seeing a hazard",
            ),
            (
                "queue",
                p.dev,
                Some(x.software),
                "The flight software shall hold two sols of commands",
            ),
            (
                "compress",
                p.dev,
                Some(x.software),
                "The flight software shall compress images before sending them",
            ),
            (
                "uhf",
                p.ada,
                None,
                "The UHF radio shall send at 2 Mbit/s to the orbiter",
            ),
            (
                "sband",
                p.ada,
                None,
                "The rover shall carry an S-band radio as a backup",
            ),
        ];
        for (key, owner, group, statement) in reqs {
            let id = self.requirement(s, self.root, level, group, statement)?;
            let patch = RequirementPatch {
                id,
                owner: Some(Some(owner)),
                ..Default::default()
            };
            self.patch(s, self.root, patch)?;
            x.r.insert(key, id);
        }
        // the motors were thought of first, but read better after the wheels
        let after = Place {
            level,
            group: Some(x.wheels),
        };
        let moved = SpecUpdate::Move {
            items: vec![Member::Group(motors)],
            to: after,
            after: Some(Member::Requirement(x.r["wheel"])),
        };
        self.to(s, p.ben, moved)?;
        let r = &x.r;
        let req = |k: &str| Member::Requirement(r[k]);
        let links = [
            ("speed", vec![req("torque"), req("hazard")]),
            ("slopes", vec![req("rocker"), req("wheel"), req("torque")]),
            ("stop", vec![req("hazard")]),
            ("energy", vec![req("array"), req("cells")]),
            ("night", vec![req("heaters"), req("cold")]),
            ("downlink", vec![req("uhf"), req("compress")]),
            ("commands", vec![req("queue"), req("sband")]),
        ];
        for (from, to) in links {
            self.link(s, r[from], to)?;
        }
        let info = vec![
            people_block("People", &[(p.ben, "Responsible"), (p.ada, "Reviewer")]),
            document_block(
                "Rationale",
                "The steepest slope on the planned route is 22° on the crater's rim. \
                 25° leaves a margin for loose soil.",
            ),
            links_block(
                "References",
                &[(
                    "Rocker-bogie suspension",
                    "https://en.wikipedia.org/wiki/Rocker-bogie",
                )],
            ),
        ];
        let patch = RequirementPatch {
            id: r["slopes"],
            info: Some(info),
            ..Default::default()
        };
        self.patch(s, self.root, patch)?;
        let info = vec![people_block(
            "People",
            &[(p.chiara, "Responsible"), (p.farid, "Reviewer")],
        )];
        let patch = RequirementPatch {
            id: r["energy"],
            info: Some(info),
            ..Default::default()
        };
        self.patch(s, self.root, patch)?;
        let ben = p.ben;
        self.to(s, ben, SpecUpdate::State(r["sband"], State::Dropped))?;
        Ok(())
    }
}
// }}}

// the plans {{{
impl Build<'_> {
    fn plan(&mut self, name: &str) -> PlinkoResult<ShortId> {
        let id = ShortId::new();
        let new = NewPlan {
            public: false,
            id,
            name: name.to_string(),
        };
        self.admin(TenantUpdateType::Plan(PlanTenantUpdate::Add(new)))?;
        Ok(id)
    }

    fn in_plan(&mut self, plan: ShortId, update: PlanUpdate) -> PlinkoResult<()> {
        self.admin(TenantUpdateType::Plan(PlanTenantUpdate::Update(
            plan,
            Box::new(update),
        )))
    }

    fn task_group(&mut self, plan: ShortId, name: &str) -> PlinkoResult<Uuid> {
        let id = Uuid::new_v4();
        let new = NewTaskGroup {
            id,
            name: name.to_string(),
            parent: Parent::Plan,
        };
        self.in_plan(plan, PlanUpdate::TaskGroup(Crud::Add(new)))?;
        Ok(id)
    }

    #[allow(clippy::too_many_arguments)]
    fn task(
        &mut self,
        plan: ShortId,
        parent: Option<Uuid>,
        name: &str,
        days: u32,
        workers: Vec<Worker>,
        after: Vec<PlanNode>,
    ) -> PlinkoResult<Uuid> {
        let id = Uuid::new_v4();
        let new = NewTask {
            id,
            name: name.to_string(),
            parent: parent.map_or(Parent::Plan, Parent::Node),
        };
        self.in_plan(plan, PlanUpdate::Task(Crud::Add(new)))?;
        let allocations = workers
            .into_iter()
            .map(|worker| Allocation {
                id: Uuid::new_v4(),
                worker,
                hours: Workload::new_const(8),
            })
            .collect();
        let patch = TaskPatch {
            id,
            duration: Some(days),
            dependencies: Some(after),
            allocations: Some(allocations),
            ..Default::default()
        };
        self.in_plan(plan, PlanUpdate::Task(Crud::Update(patch)))?;
        Ok(id)
    }

    fn milestone(
        &mut self,
        plan: ShortId,
        name: &str,
        after: Vec<PlanNode>,
        tie: Option<(ShortId, Uuid)>,
    ) -> PlinkoResult<Uuid> {
        let id = Uuid::new_v4();
        let new = NewMilestone {
            id,
            name: name.to_string(),
            parent: Parent::Plan,
            shared_from: None,
        };
        self.in_plan(plan, PlanUpdate::Milestone(Crud::Add(new)))?;
        let tie = tie.map(|(spec, event)| Tie {
            spec,
            event,
            name: String::new(),
        });
        let patch = MilestonePatch {
            id,
            dependencies: Some(after),
            tie: tie.map(Some),
            ..Default::default()
        };
        self.in_plan(plan, PlanUpdate::Milestone(Crud::Update(patch)))?;
        Ok(id)
    }

    fn status(&mut self, (plan, task): (ShortId, Uuid), status: Status) -> PlinkoResult<()> {
        scheduler::schedule(&mut self.tenant);
        let state = self.tenant.plans()[&plan].tasks()[&task].persistent_state();
        let patch = TaskPatch {
            id: task,
            persistent_state: Some(PersistentState { status, ..state }),
            ..Default::default()
        };
        self.in_plan(plan, PlanUpdate::Task(Crud::Update(patch)))
    }

    fn plans(&mut self, p: &People, x: &SpecIds) -> PlinkoResult<Plans> {
        let user = Worker::User;
        let task = PlanNode::Task;
        let mut t = std::collections::HashMap::new();
        let build = self.plan("Rover build")?;
        for person in [p.ada, p.elena] {
            self.in_plan(
                build,
                PlanUpdate::User(Crud::Add(NewPlanUser { id: person })),
            )?;
        }
        self.in_plan(build, PlanUpdate::Group(p.hardware, true))?;
        let srr = self.milestone(build, "SRR", vec![], Some((x.id, x.srr)))?;
        let pdr = self.milestone(build, "PDR", vec![], Some((x.id, x.pdr)))?;

        let mobility = self.task_group(build, "Mobility")?;
        let trade = self.task(
            build,
            Some(mobility),
            "Wheel and motor trade study",
            4,
            vec![user(p.ben)],
            vec![PlanNode::Milestone(srr)],
        )?;
        let suspension = self.task(
            build,
            Some(mobility),
            "Suspension design",
            10,
            vec![user(p.ben)],
            vec![task(trade)],
        )?;
        let rig = self.task(
            build,
            Some(mobility),
            "Motor test rig",
            5,
            vec![user(p.farid)],
            vec![task(trade)],
        )?;
        let cold = self.task(
            build,
            Some(mobility),
            "Motor cold test",
            4,
            vec![user(p.elena)],
            vec![task(rig)],
        )?;
        let power = self.task_group(build, "Power")?;
        let array = self.task(
            build,
            Some(power),
            "Solar array sizing",
            4,
            vec![user(p.chiara)],
            vec![PlanNode::Milestone(srr)],
        )?;
        let cells = self.task(
            build,
            Some(power),
            "Battery cell selection",
            6,
            vec![user(p.chiara)],
            vec![task(array)],
        )?;
        let board = self.task(
            build,
            Some(power),
            "Heater control board",
            8,
            vec![Worker::Collection(Collection::new(None, [p.electrical]))],
            vec![task(cells)],
        )?;
        let cdr = self.milestone(
            build,
            "CDR",
            vec![
                PlanNode::Milestone(pdr),
                task(suspension),
                task(cold),
                task(board),
            ],
            Some((x.id, x.cdr)),
        )?;
        let assemble = self.task(
            build,
            None,
            "Assemble the drive train",
            8,
            vec![user(p.farid), user(p.ben)],
            vec![PlanNode::Milestone(cdr)],
        )?;
        let integration = self.milestone(build, "Integration test", vec![task(assemble)], None)?;
        let tvac = self.task(
            build,
            None,
            "Thermal vacuum test",
            6,
            vec![user(p.elena)],
            vec![PlanNode::Milestone(integration)],
        )?;
        let trr = self.milestone(build, "TRR", vec![task(tvac)], Some((x.id, x.trr)))?;
        let delivery = self.milestone(
            build,
            "Delivery",
            vec![PlanNode::Milestone(trr)],
            Some((x.id, x.delivery)),
        )?;
        let patch = MilestonePatch {
            id: delivery,
            time_constraint: Some(TimeConstraint::Latest(self.after(110))),
            ..Default::default()
        };
        self.in_plan(build, PlanUpdate::Milestone(Crud::Update(patch)))?;
        let target = NewTarget {
            id: Uuid::new_v4(),
            node: PlanNode::Milestone(delivery),
            priority: 0,
        };
        self.in_plan(build, PlanUpdate::Target(Crud::Add(target)))?;
        let description = "The wheels, suspension and drive motors, designed after the \
                           trade study and tested cold before CDR.";
        self.in_plan(
            build,
            PlanUpdate::Describe(PlanNode::TaskGroup(mobility), Some(description.to_string())),
        )?;
        let todo = |text: &str, done| TodoItem {
            id: Uuid::new_v4(),
            text: text.to_string(),
            done,
        };
        let checklist = NewDataBlock {
            id: Uuid::new_v4(),
            title: "Checklist".to_string(),
            content: BlockContent::TodoList(vec![
                todo("Book the cold chamber", true),
                todo("Fit the thermocouples", false),
                todo("Write up the results", false),
            ]),
        };
        self.in_plan(build, PlanUpdate::Data(task(cold), Crud::Add(checklist)))?;
        let drawings = NewDataBlock {
            id: Uuid::new_v4(),
            title: "Links".to_string(),
            content: BlockContent::Links(vec![Link {
                id: Uuid::new_v4(),
                name: "Rocker-bogie".to_string(),
                url: "https://en.wikipedia.org/wiki/Rocker-bogie".to_string(),
            }]),
        };
        self.in_plan(
            build,
            PlanUpdate::Data(task(suspension), Crud::Add(drawings)),
        )?;
        for (key, id) in [
            ("trade", trade),
            ("suspension", suspension),
            ("rig", rig),
            ("cold", cold),
            ("array", array),
            ("cells", cells),
            ("board", board),
            ("assemble", assemble),
            ("tvac", tvac),
        ] {
            t.insert(key, (build, id));
        }

        let ground = self.plan("Ground software")?;
        for person in [p.dev, p.ada] {
            self.in_plan(
                ground,
                PlanUpdate::User(Crud::Add(NewPlanUser { id: person })),
            )?;
        }
        let queue = self.task(ground, None, "Command queue", 6, vec![user(p.dev)], vec![])?;
        let hazard = self.task(
            ground,
            None,
            "Hazard stop",
            5,
            vec![user(p.dev)],
            vec![task(queue)],
        )?;
        let compress = self.task(
            ground,
            None,
            "Image compression",
            7,
            vec![user(p.dev)],
            vec![task(hazard)],
        )?;
        let copy = Uuid::new_v4();
        let new = NewMilestone {
            id: copy,
            name: "Integration test".to_string(),
            parent: Parent::Plan,
            shared_from: Some(SharedFrom {
                plan: build,
                milestone: integration,
            }),
        };
        self.in_plan(ground, PlanUpdate::Milestone(Crud::Add(new)))?;
        let patch = MilestonePatch {
            id: copy,
            dependencies: Some(vec![task(compress)]),
            ..Default::default()
        };
        self.in_plan(ground, PlanUpdate::Milestone(Crud::Update(patch)))?;
        self.task(
            ground,
            None,
            "Ground station dry run",
            3,
            vec![user(p.dev), user(p.ada)],
            vec![PlanNode::Milestone(copy)],
        )?;
        for (key, id) in [("queue", queue), ("hazard", hazard), ("compress", compress)] {
            t.insert(key, (ground, id));
        }
        Ok(Plans { build, srr, pdr, t })
    }
}
// }}}

// the weeks before today {{{
impl Build<'_> {
    fn work(&mut self, s: ShortId, req: Uuid, tasks: &[(ShortId, Uuid)]) -> PlinkoResult<()> {
        let mut info = self.tenant.specs()[&s].requirements()[&req].info().to_vec();
        let work = tasks.iter().map(|(plan, node)| Work {
            plan: *plan,
            node: *node,
        });
        info.push(Block {
            id: Uuid::new_v4(),
            name: "Work".to_string(),
            kind: BlockKind::Work(work.collect()),
        });
        let patch = RequirementPatch {
            id: req,
            info: Some(info),
            ..Default::default()
        };
        self.patch(s, self.root, patch)
    }

    fn reached(&mut self, plan: ShortId, milestone: Uuid) -> PlinkoResult<()> {
        let patch = MilestonePatch {
            id: milestone,
            persistent_state: Some(milestone::PersistentState {
                actual_date: Some(self.day),
            }),
            ..Default::default()
        };
        self.in_plan(plan, PlanUpdate::Milestone(Crud::Update(patch)))
    }

    fn sign(&mut self, s: ShortId, who: Uuid, event: Uuid) -> PlinkoResult<()> {
        self.to(s, who, SpecUpdate::Event(EventUpdate::Sign(event)))
    }

    fn complete(&mut self, s: ShortId, event: Uuid) -> PlinkoResult<()> {
        let update = EventUpdate::Complete {
            id: event,
            head: Vec::new(),
        };
        self.to(s, self.root, SpecUpdate::Event(update))
    }

    fn history(&mut self, p: &People, mut x: SpecIds, plans: &Plans) -> PlinkoResult<()> {
        let s = x.id;
        let t = &plans.t;
        self.on(1)?;
        // a statement worded again before the review
        let patch = RequirementPatch {
            id: x.r["commands"],
            statement: Some("The rover shall act on commands from the ground within 20 minutes of their sending, and say it has".to_string()),
            ..Default::default()
        };
        self.patch(s, p.ada, patch)?;

        // SRR
        self.on(7)?;
        let mission = self.item(s, x.srr, ReviewKind::Baseline(Frozen::Level(x.mission)))?;
        let checked = self.item(s, x.srr, ReviewKind::Satisfied(Checked::Level(x.mission)))?;
        self.decide(
            s,
            x.srr,
            mission,
            Decision::Accept,
            "Agreed with the science team.",
        )?;
        self.decide(
            s,
            x.srr,
            checked,
            Decision::Accept,
            "Each mission requirement is covered by the system level.",
        )?;
        self.sign(s, p.ada, x.srr)?;
        self.sign(s, self.root, x.srr)?;
        self.complete(s, x.srr)?;
        self.reached(plans.build, plans.srr)?;
        self.on(8)?;
        self.status(t["trade"], Status::InProgress)?;
        self.status(t["array"], Status::InProgress)?;
        self.status(t["queue"], Status::InProgress)?;

        // the subsystem level, then work on it
        self.on(12)?;
        self.subsystem(p, &mut x)?;
        self.status(t["trade"], Status::Completed)?;
        self.status(t["array"], Status::Completed)?;
        self.on(14)?;
        self.status(t["suspension"], Status::InProgress)?;
        self.status(t["rig"], Status::InProgress)?;
        self.status(t["cells"], Status::InProgress)?;
        self.work(s, x.r["array"], &[t["array"]])?;
        self.work(s, x.r["cells"], &[t["cells"]])?;
        self.work(s, x.r["cold"], &[t["rig"], t["cold"]])?;
        self.work(s, x.r["rocker"], &[t["suspension"]])?;
        self.work(s, x.r["hazard"], &[t["hazard"]])?;
        self.work(s, x.r["queue"], &[t["queue"]])?;
        self.work(s, x.r["compress"], &[t["compress"]])?;

        // the mission level is locked, so a change to it waits for PDR
        self.on(20)?;
        let longer = RequirementPatch {
            id: x.r["traverse"],
            statement: Some(
                "The rover shall traverse 12 km of crater floor over the mission".to_string(),
            ),
            ..Default::default()
        };
        let longer = SpecUpdate::Requirement(Crud::Update(longer));
        let longer = self.stage(s, p.ada, x.pdr, longer)?;
        let fewer = RequirementPatch {
            id: x.r["samples"],
            statement: Some("The rover shall collect and cache 8 soil samples".to_string()),
            ..Default::default()
        };
        let fewer = SpecUpdate::Requirement(Crud::Update(fewer));
        let fewer = self.stage(s, p.ada, x.pdr, fewer)?;
        self.status(t["queue"], Status::Completed)?;
        self.status(t["hazard"], Status::InProgress)?;
        let evidence = vec![
            people_block("Verified", &[(p.elena, "Verified by")]),
            links_block(
                "Results",
                &[(
                    "Array sizing note",
                    "https://example.com/rover/array-sizing",
                )],
            ),
        ];
        self.to(s, p.chiara, SpecUpdate::Evidence(x.r["array"], evidence))?;
        self.to(
            s,
            p.chiara,
            SpecUpdate::State(x.r["array"], State::Completed),
        )?;
        self.to(s, p.dev, SpecUpdate::State(x.r["queue"], State::Completed))?;

        // PDR
        self.on(START - 8)?;
        self.status(t["rig"], Status::Completed)?;
        self.status(t["cells"], Status::Completed)?;
        self.status(t["cold"], Status::InProgress)?;
        let checked = self.item(s, x.pdr, ReviewKind::Satisfied(Checked::Group(x.power)))?;
        let mobility = self.item(s, x.pdr, ReviewKind::Baseline(Frozen::Group(x.mobility)))?;
        self.decide(
            s,
            x.pdr,
            longer,
            Decision::Accept,
            "The new landing site is further from the crater.",
        )?;
        self.decide(
            s,
            x.pdr,
            fewer,
            Decision::Reject,
            "The science team needs all 12.",
        )?;
        self.decide(
            s,
            x.pdr,
            checked,
            Decision::Accept,
            "The array and battery are sized; heaters follow at CDR.",
        )?;
        self.decide(s, x.pdr, mobility, Decision::Accept, "")?;
        self.sign(s, p.ada, x.pdr)?;
        self.sign(s, p.ben, x.pdr)?;
        self.sign(s, self.root, x.pdr)?;
        self.complete(s, x.pdr)?;
        self.reached(plans.build, plans.pdr)?;
        self.to(
            s,
            p.chiara,
            SpecUpdate::State(x.r["cells"], State::Completed),
        )?;

        // since PDR: CDR is being got ready
        self.on(START - 4)?;
        let faster = RequirementPatch {
            id: x.r["downlink"],
            statement: Some("The rover shall send 300 Mbit to the orbiter each sol".to_string()),
            ..Default::default()
        };
        self.stage(
            s,
            p.ada,
            x.cdr,
            SpecUpdate::Requirement(Crud::Update(faster)),
        )?;
        let new = NewRequirement {
            id: Uuid::new_v4(),
            statement: "The flight software shall log every command it acts on".to_string(),
            document: String::new(),
            place: Place {
                level: x.subsystem,
                group: Some(x.software),
            },
            after: self.last_in(
                s,
                Place {
                    level: x.subsystem,
                    group: Some(x.software),
                },
            ),
        };
        self.stage(s, p.dev, x.cdr, SpecUpdate::Requirement(Crud::Add(new)))?;
        let system = self.item(s, x.cdr, ReviewKind::Baseline(Frozen::Level(x.system)))?;
        let wheels = self.item(s, x.cdr, ReviewKind::Satisfied(Checked::Group(x.wheels)))?;
        self.item(s, x.cdr, ReviewKind::Satisfied(Checked::Level(x.subsystem)))?;
        self.decide(s, x.cdr, system, Decision::Accept, "")?;
        self.decide(
            s,
            x.cdr,
            wheels,
            Decision::Accept,
            "Suspension drawings checked by Ada.",
        )?;
        self.sign(s, p.ada, x.cdr)?;
        self.on(START - 1)?;
        self.status(t["hazard"], Status::Completed)?;
        self.status(t["compress"], Status::InProgress)?;
        let tidy = RequirementPatch {
            id: x.r["wheel"],
            statement: Some(
                "Each wheel shall be 25 cm across, with grousers 1 cm deep".to_string(),
            ),
            ..Default::default()
        };
        self.patch(s, p.ben, tidy)?;
        self.on(START)?;
        Ok(())
    }
}
// }}}
