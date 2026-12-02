// modules {{{
use std::collections::{HashMap, HashSet};

use chrono::{DateTime, NaiveDate};
use plinko::{
    availability::workload::Workload,
    availability::{
        rule::{NewRule, RuleKind},
        rule_set::RuleSetUpdate,
    },
    common::{crud::Crud, dates::DateRange, error::PlinkoResult, short_id::ShortId},
    multitenancy::{
        tenant::*,
        tenant_update::{PlanTenantUpdate, TenantUpdate, TenantUpdateType},
        user::{NewTenantLoginUser, Role, TenantLoginUser, TenantLoginUserPatch},
        user_group::{NewTenantUserGroup, TenantUserGroupPatch},
    },
    planner::items::{
        parent::Parent,
        task::{
            self, Allocation, Assignee, Collection, NewTask, PersistentState, Status, TaskPatch,
            Worker,
        },
    },
    planner::resources::{tag::NewTag, user::NewPlanUser},
    planner::{
        plan::{DefaultWorker, NewPlan, Plan, PlanSchedulerDataPatch},
        plan_update::PlanUpdate,
    },
    scheduler::state::{PlanVolatileState, TenantVolatileState},
};
use uuid::Uuid;
// }}}

// helpers {{{
fn d(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2024, 1, day).unwrap()
}

fn new_tenant() -> (Tenant, Uuid) {
    let tenant = Tenant::new(ShortId::new(), "Example Tenant".to_string(), d(1));
    let root = *tenant.users().keys().next().unwrap();
    (tenant, root)
}

fn apply(tenant: &mut Tenant, actor: Uuid, update_type: TenantUpdateType) -> PlinkoResult<()> {
    tenant.apply_update(TenantUpdate {
        time: DateTime::from_timestamp(978307200, 0).expect("time should be fine"),
        actor,
        update_type,
    })
}

fn add_user(tenant: &mut Tenant, actor: Uuid, role: Role) -> Uuid {
    let id = Uuid::new_v4();
    let new = NewTenantLoginUser {
        id,
        name: "User".to_string(),
        email: format!("{id}@example.com"),
        role,
    };
    apply(tenant, actor, TenantUpdateType::User(Crud::Add(new))).unwrap();
    id
}

fn add_group(
    tenant: &mut Tenant,
    actor: Uuid,
    parent: Option<Uuid>,
    users: &[Uuid],
) -> PlinkoResult<Uuid> {
    let id = Uuid::new_v4();
    let new = NewTenantUserGroup {
        id,
        name: "Group".to_string(),
        parent,
        users: users.iter().copied().collect(),
    };
    apply(tenant, actor, TenantUpdateType::UserGroup(Crud::Add(new))).map(|()| id)
}

fn add_plan(tenant: &mut Tenant, actor: Uuid) -> PlinkoResult<ShortId> {
    let id = ShortId::new();
    let new = NewPlan {
        public: false,
        id,
        name: "My Plan".to_string(),
    };
    let update = TenantUpdateType::Plan(PlanTenantUpdate::Add(new));
    apply(tenant, actor, update).map(|()| id)
}

fn plan_update(
    tenant: &mut Tenant,
    actor: Uuid,
    plan: ShortId,
    update: PlanUpdate,
) -> PlinkoResult<()> {
    let update = TenantUpdateType::Plan(PlanTenantUpdate::Update(plan, Box::new(update)));
    apply(tenant, actor, update)
}

fn add_task(tenant: &mut Tenant, actor: Uuid, plan: ShortId) -> PlinkoResult<()> {
    let task = NewTask {
        id: Uuid::new_v4(),
        name: "Task".to_string(),
        parent: Parent::Plan,
    };
    plan_update(tenant, actor, plan, PlanUpdate::Task(Crud::Add(task)))
}
// }}}

// create_tenant_with_root_admin {{{
#[test]
fn create_tenant_with_root_admin() {
    let tenant_id = ShortId::new();
    let tenant_with_root = Tenant::new(tenant_id, "Example Tenant".to_string(), d(1));
    assert_eq!(*tenant_with_root.id(), tenant_id);
    assert_eq!(tenant_with_root.name(), "Example Tenant");
    assert_eq!(*tenant_with_root.plans(), HashMap::<ShortId, Plan>::new());
    let users = tenant_with_root.users();
    assert!(users.len() == 1);
    let (_, user) = users.iter().next().unwrap();
    assert_eq!(user.name(), "Root User");
    assert_eq!(user.email(), "root@localhost");
    assert_eq!(user.role(), Role::Admin);
}
// }}}

// create_tenant_with_login {{{
#[test]
fn create_tenant_with_login() {
    let user = TenantLoginUser::new(
        "Alice".to_string(),
        "alice@example.com".to_string(),
        Role::Admin,
    );
    let user_id = *user.id();
    let tenant = Tenant::new_with_login(ShortId::new(), "Example Tenant".to_string(), d(1), user);
    assert_eq!(tenant.users().len(), 1);
    assert_eq!(tenant.users()[&user_id].email(), "alice@example.com");
}
// }}}

// plan_updates_through_tenant {{{
#[test]
fn plan_updates_through_tenant() {
    let (mut tenant, root) = new_tenant();
    let plan_id = add_plan(&mut tenant, root).unwrap();
    assert!(tenant.plans()[&plan_id].users().contains_key(&root));

    add_task(&mut tenant, root, plan_id).unwrap();
    assert_eq!(tenant.plans()[&plan_id].tasks().len(), 1);

    let remove = TenantUpdateType::Plan(PlanTenantUpdate::Remove(plan_id));
    apply(&mut tenant, root, remove).unwrap();
    assert!(tenant.plans().is_empty());
}
// }}}

// missing_plan_update_errors {{{
#[test]
fn missing_plan_update_errors() {
    let (mut tenant, root) = new_tenant();
    let remove = TenantUpdateType::Plan(PlanTenantUpdate::Remove(ShortId::new()));
    assert!(apply(&mut tenant, root, remove).is_err());
}
// }}}

// unknown_actor_is_forbidden {{{
#[test]
fn unknown_actor_is_forbidden() {
    let (mut tenant, _) = new_tenant();
    assert!(add_plan(&mut tenant, Uuid::new_v4()).is_err());
}
// }}}

// members_only_edit_their_own_plans {{{
#[test]
fn members_only_edit_their_own_plans() {
    let (mut tenant, root) = new_tenant();
    let (alice, bob) = (
        add_user(&mut tenant, root, Role::Member),
        add_user(&mut tenant, root, Role::Member),
    );
    let plan = add_plan(&mut tenant, alice).unwrap();
    add_task(&mut tenant, alice, plan).unwrap();
    assert!(add_task(&mut tenant, bob, plan).is_err());
    add_task(&mut tenant, root, plan).unwrap();

    // bob can be added by someone in the plan, after which he can edit it
    let new = NewPlanUser { id: bob };
    plan_update(&mut tenant, alice, plan, PlanUpdate::User(Crud::Add(new))).unwrap();
    add_task(&mut tenant, bob, plan).unwrap();

    // but only an admin deletes it
    let remove = TenantUpdateType::Plan(PlanTenantUpdate::Remove(plan));
    assert!(apply(&mut tenant, alice, remove.clone()).is_err());
    assert!(tenant.plans().contains_key(&plan));

    // only users that exist in the tenant can be added to a plan
    let ghost = NewPlanUser { id: Uuid::new_v4() };
    let ghost = PlanUpdate::User(Crud::Add(ghost));
    assert!(plan_update(&mut tenant, alice, plan, ghost).is_err());
}
// }}}

// only_admins_manage_users_and_groups {{{
#[test]
fn only_admins_manage_users_and_groups() {
    let (mut tenant, root) = new_tenant();
    let alice = add_user(&mut tenant, root, Role::Member);
    let new = NewTenantLoginUser {
        id: Uuid::new_v4(),
        name: "Bob".to_string(),
        email: "bob@example.com".to_string(),
        role: Role::Member,
    };
    assert!(apply(&mut tenant, alice, TenantUpdateType::User(Crud::Add(new))).is_err());
    assert!(add_group(&mut tenant, alice, None, &[]).is_err());

    // members can edit their own profile but not their role
    let patch = |role| TenantLoginUserPatch {
        id: alice,
        name: Some("Alice".to_string()),
        role,
        ..Default::default()
    };
    let profile = TenantUpdateType::User(Crud::Update(patch(None)));
    apply(&mut tenant, alice, profile).unwrap();
    assert_eq!(tenant.users()[&alice].name(), "Alice");
    let promote = TenantUpdateType::User(Crud::Update(patch(Some(Role::Admin))));
    assert!(apply(&mut tenant, alice, promote).is_err());
    assert_eq!(tenant.users()[&alice].role(), Role::Member);
}
// }}}

// user_groups_nest_and_include_subgroup_members {{{
#[test]
fn user_groups_nest_and_include_subgroup_members() {
    let (mut tenant, root) = new_tenant();
    let (alice, bob) = (
        add_user(&mut tenant, root, Role::Member),
        add_user(&mut tenant, root, Role::Member),
    );
    let team = add_group(&mut tenant, root, None, &[alice]).unwrap();
    let subteam = add_group(&mut tenant, root, Some(team), &[bob]).unwrap();
    assert_eq!(tenant.group_members(team), HashSet::from([alice, bob]));
    assert_eq!(tenant.group_members(subteam), HashSet::from([bob]));

    // loops, missing parents and non-tenant members are rejected
    let loops = TenantUserGroupPatch {
        id: team,
        parent: Some(Some(subteam)),
        ..Default::default()
    };
    let loops = TenantUpdateType::UserGroup(Crud::Update(loops));
    assert!(apply(&mut tenant, root, loops).is_err());
    assert!(add_group(&mut tenant, root, Some(Uuid::new_v4()), &[]).is_err());
    assert!(add_group(&mut tenant, root, None, &[Uuid::new_v4()]).is_err());
    assert_eq!(tenant.user_groups().len(), 2);

    // groups with subgroups or users that are in them cannot be removed
    let remove = |id| TenantUpdateType::UserGroup(Crud::Remove(id));
    assert!(apply(&mut tenant, root, remove(team)).is_err());
    apply(&mut tenant, root, remove(subteam)).unwrap();
    apply(&mut tenant, root, remove(team)).unwrap();
}
// }}}

// collections_ask_for_the_tenants_tags_and_groups {{{
fn add_tag(tenant: &mut Tenant, actor: Uuid) -> PlinkoResult<Uuid> {
    let id = Uuid::new_v4();
    let new = NewTag {
        id,
        name: "Tag".to_string(),
    };
    apply(tenant, actor, TenantUpdateType::Tag(Crud::Add(new))).map(|()| id)
}

fn tag_user(tenant: &mut Tenant, actor: Uuid, user: Uuid, tags: &[Uuid]) -> PlinkoResult<()> {
    let patch = TenantLoginUserPatch {
        id: user,
        tags: Some(tags.iter().copied().collect()),
        ..Default::default()
    };
    apply(tenant, actor, TenantUpdateType::User(Crud::Update(patch)))
}

fn ask(
    tenant: &mut Tenant,
    root: Uuid,
    plan: ShortId,
    task: Uuid,
    worker: Option<Worker>,
) -> PlinkoResult<()> {
    let patch = task_patch(task, |p| {
        let asked = worker.map(|w| Allocation::new(w, 4));
        p.allocations = Some(asked.into_iter().collect());
    });
    plan_update(tenant, root, plan, PlanUpdate::Task(Crud::Update(patch)))
}

#[test]
fn collections_ask_for_the_tenants_tags_and_groups() {
    let (mut tenant, root) = new_tenant();
    let (alice, bob) = (
        add_user(&mut tenant, root, Role::Member),
        add_user(&mut tenant, root, Role::Member),
    );
    // only admins make tags and give them to people
    assert!(add_tag(&mut tenant, alice).is_err());
    let tag = add_tag(&mut tenant, root).unwrap();
    assert!(tag_user(&mut tenant, alice, alice, &[tag]).is_err());
    assert!(tag_user(&mut tenant, root, alice, &[Uuid::new_v4()]).is_err());
    tag_user(&mut tenant, root, alice, &[tag]).unwrap();
    let team = add_group(&mut tenant, root, None, &[alice, bob]).unwrap();

    let plan = add_plan(&mut tenant, root).unwrap();
    let task = add_task_for_placeholder(&mut tenant, root, plan);
    let missing = Collection::new(None, [Uuid::new_v4()]);
    assert!(
        ask(
            &mut tenant,
            root,
            plan,
            task,
            Some(Worker::Collection(missing))
        )
        .is_err()
    );
    let tagged = Collection::new(Some(team), [tag]);
    // people of the plan, in the group, with every tag; with nobody it cannot be asked for
    let members = |tenant: &Tenant| tenant.collection_members(&tenant.plans()[&plan], &tagged);
    assert!(members(&tenant).is_empty());
    let asked = Some(Worker::Collection(tagged.clone()));
    assert!(ask(&mut tenant, root, plan, task, asked.clone()).is_err());
    for user in [alice, bob] {
        let join = PlanUpdate::User(Crud::Add(NewPlanUser { id: user }));
        plan_update(&mut tenant, root, plan, join).unwrap();
    }
    assert_eq!(members(&tenant), [alice]);
    ask(&mut tenant, root, plan, task, asked).unwrap();

    // what a task asks for stays
    let remove_tag = || TenantUpdateType::Tag(Crud::Remove(tag));
    let remove_group = || TenantUpdateType::UserGroup(Crud::Remove(team));
    assert!(apply(&mut tenant, root, remove_tag()).is_err());
    assert!(apply(&mut tenant, root, remove_group()).is_err());
    ask(&mut tenant, root, plan, task, None).unwrap();
    apply(&mut tenant, root, remove_tag()).unwrap();
    assert!(tenant.users()[&alice].tags().is_empty());
    apply(&mut tenant, root, remove_group()).unwrap();
}
// }}}

// workers_that_need_one_person_twice_are_not_saved {{{
#[test]
fn workers_that_need_one_person_twice_are_not_saved() {
    let (mut tenant, root) = new_tenant();
    let alice = add_user(&mut tenant, root, Role::Member);
    let tag = add_tag(&mut tenant, root).unwrap();
    tag_user(&mut tenant, root, alice, &[tag]).unwrap();
    let plan = add_plan(&mut tenant, root).unwrap();
    plan_update(&mut tenant, root, plan, PlanUpdate::join(alice)).unwrap();
    let task = add_task_for_placeholder(&mut tenant, root, plan);
    let staff = |tenant: &mut Tenant, workers: Vec<Worker>| {
        let patch = task_patch(task, |p| {
            p.allocations = Some(workers.into_iter().map(|w| Allocation::new(w, 4)).collect());
        });
        plan_update(tenant, root, plan, PlanUpdate::Task(Crud::Update(patch)))
    };
    let tagged = Worker::Collection(Collection::new(None, [tag]));
    // alice by name and a tag only she has
    assert!(staff(&mut tenant, vec![Worker::User(alice), tagged.clone()]).is_err());
    // the placeholder is nobody, so it never takes a person
    staff(&mut tenant, vec![Worker::User(alice), Worker::Placeholder]).unwrap();
    staff(&mut tenant, vec![tagged.clone(), Worker::Placeholder]).unwrap();
    // with someone else to have the tag, both can be filled
    let bob = add_user(&mut tenant, root, Role::Member);
    tag_user(&mut tenant, root, bob, &[tag]).unwrap();
    let join = PlanUpdate::User(Crud::Add(NewPlanUser { id: bob }));
    plan_update(&mut tenant, root, plan, join).unwrap();
    staff(&mut tenant, vec![Worker::User(alice), tagged]).unwrap();
}
// }}}

// holiday {{{
fn holiday(day: NaiveDate) -> RuleSetUpdate<Workload> {
    let new = NewRule {
        name: String::new(),
        stop_day: Some(day + chrono::Days::new(1)),
        id: Uuid::new_v4(),
        start_day: day,
        kind: RuleKind::Holiday,
    };
    RuleSetUpdate::Rule(Crud::Add(new))
}
// }}}

// availability_is_edited_by_the_user_or_an_admin {{{
#[test]
fn availability_is_edited_by_the_user_or_an_admin() {
    let (mut tenant, root) = new_tenant();
    let (alice, bob) = (
        add_user(&mut tenant, root, Role::Member),
        add_user(&mut tenant, root, Role::Member),
    );
    let day = NaiveDate::from_ymd_opt(2024, 1, 3).unwrap(); // a Wednesday
    let availability = |user, update| TenantUpdateType::Availability(user, update);

    apply(&mut tenant, alice, availability(alice, holiday(day))).unwrap();
    assert_eq!(tenant.users()[&alice].availability().value_on(day).get(), 0);
    assert_eq!(tenant.users()[&bob].availability().value_on(day).get(), 8);

    assert!(apply(&mut tenant, bob, availability(alice, holiday(day))).is_err());
    apply(&mut tenant, root, availability(alice, holiday(day))).unwrap();
    assert_eq!(tenant.users()[&alice].availability().rules().len(), 3);

    let missing = availability(Uuid::new_v4(), holiday(day));
    assert!(apply(&mut tenant, root, missing).is_err());
}
// }}}

// new_users_and_plans_start_from_the_default_schedule {{{
#[test]
fn new_users_and_plans_start_from_the_default_schedule() {
    let (mut tenant, root) = new_tenant();
    let member = add_user(&mut tenant, root, Role::Member);
    let day = NaiveDate::from_ymd_opt(2024, 1, 3).unwrap(); // a Wednesday
    let default = |update| TenantUpdateType::DefaultSchedule(update);

    assert!(apply(&mut tenant, member, default(holiday(day))).is_err());
    apply(&mut tenant, root, default(holiday(day))).unwrap();
    assert_eq!(tenant.default_schedule().value_on(day).get(), 0);
    assert_eq!(
        tenant.visible_to(&member).default_schedule(),
        tenant.default_schedule()
    );

    // those there already keep what they had, what is added afterwards starts from the default
    assert_eq!(
        tenant.users()[&member].availability().value_on(day).get(),
        8
    );
    let newcomer = add_user(&mut tenant, root, Role::Member);
    assert_eq!(
        tenant.users()[&newcomer].availability(),
        tenant.default_schedule()
    );
    // a new plan follows the default
    let plan = add_plan(&mut tenant, member).unwrap();
    assert!(tenant.plans()[&plan].follows_tenant());

    // and changing the default later does not reach back to people, but does to plans
    let later = NaiveDate::from_ymd_opt(2024, 1, 4).unwrap();
    apply(&mut tenant, root, default(holiday(later))).unwrap();
    assert_eq!(
        tenant.users()[&newcomer]
            .availability()
            .value_on(later)
            .get(),
        8
    );
    let hours = |t: &Tenant| t.plan_hours(&t.plans()[&plan]).value_on(later).get();
    assert_eq!(hours(&tenant), 0);
}
// }}}

// a_plan_keeps_its_own_hours_while_it_follows_the_tenants {{{
#[test]
fn a_plan_keeps_its_own_hours_while_it_follows_the_tenants() {
    let (mut tenant, root) = new_tenant();
    let plan = add_plan(&mut tenant, root).unwrap();
    let (day, other) = (
        NaiveDate::from_ymd_opt(2024, 1, 3).unwrap(),
        NaiveDate::from_ymd_opt(2024, 1, 4).unwrap(),
    );
    let hours = |t: &Tenant, on: NaiveDate| t.plan_hours(&t.plans()[&plan]).value_on(on).get();
    let own = |own: bool| PlanUpdate::OwnHours(own);
    // following the tenant's, its own are not changed
    assert!(
        plan_update(
            &mut tenant,
            root,
            plan,
            PlanUpdate::Availability(holiday(day))
        )
        .is_err()
    );
    // its own start as a copy of the tenant's, which a company holiday then does not reach
    let company = TenantUpdateType::DefaultSchedule(holiday(other));
    plan_update(&mut tenant, root, plan, own(true)).unwrap();
    plan_update(
        &mut tenant,
        root,
        plan,
        PlanUpdate::Availability(holiday(day)),
    )
    .unwrap();
    apply(&mut tenant, root, company).unwrap();
    assert_eq!((hours(&tenant, day), hours(&tenant, other)), (0, 8));
    // following again keeps its own, for when it uses them again
    plan_update(&mut tenant, root, plan, own(false)).unwrap();
    assert_eq!((hours(&tenant, day), hours(&tenant, other)), (8, 0));
    plan_update(&mut tenant, root, plan, own(true)).unwrap();
    assert_eq!((hours(&tenant, day), hours(&tenant, other)), (0, 8));
    // until they are reset to the tenant's
    plan_update(&mut tenant, root, plan, PlanUpdate::ResetHours).unwrap();
    assert_eq!((hours(&tenant, day), hours(&tenant, other)), (8, 0));
    assert!(!tenant.plans()[&plan].follows_tenant());
}
// }}}

// calendars_are_rebuilt_only_when_availability_changes {{{
#[test]
fn calendars_are_rebuilt_only_when_availability_changes() {
    let (mut tenant, root) = new_tenant();
    let alice = add_user(&mut tenant, root, Role::Member);
    let (from, until) = (
        NaiveDate::from_ymd_opt(2024, 1, 1).unwrap(),
        NaiveDate::from_ymd_opt(2024, 1, 31).unwrap(),
    );
    assert!(tenant.calendar(&alice).is_none());
    tenant.refresh_calendars(from, until);
    let day = NaiveDate::from_ymd_opt(2024, 1, 3).unwrap();
    assert_eq!(tenant.calendar(&alice).unwrap().on(day).unwrap().get(), 8);

    // unrelated updates keep the calendar, availability updates clear it until the next refresh
    add_plan(&mut tenant, root).unwrap();
    assert!(tenant.calendar(&alice).is_some());
    let update = TenantUpdateType::Availability(alice, holiday(day));
    apply(&mut tenant, alice, update).unwrap();
    assert!(tenant.calendar(&alice).is_none());
    assert!(tenant.calendar(&root).is_some());
    tenant.refresh_calendars(from, until);
    assert_eq!(tenant.calendar(&alice).unwrap().on(day).unwrap().get(), 0);

    // a wider range forces a rebuild, and removing a user drops theirs
    let wider = NaiveDate::from_ymd_opt(2024, 2, 29).unwrap();
    tenant.refresh_calendars(from, wider);
    assert_eq!(tenant.calendar(&alice).unwrap().end(), wider);
    apply(
        &mut tenant,
        root,
        TenantUpdateType::User(Crud::Remove(alice)),
    )
    .unwrap();
    assert!(tenant.calendar(&alice).is_none());
}
// }}}

// plan_default_calendars_are_cached_until_their_rules_change {{{
#[test]
fn plan_default_calendars_are_cached_until_their_rules_change() {
    let (mut tenant, root) = new_tenant();
    let plan = add_plan(&mut tenant, root).unwrap();
    let other = add_plan(&mut tenant, root).unwrap();
    let day = NaiveDate::from_ymd_opt(2024, 1, 3).unwrap();
    let (from, until) = (day, NaiveDate::from_ymd_opt(2024, 1, 31).unwrap());
    tenant.refresh_calendars(from, until);
    assert_eq!(
        tenant.plan_calendar(&plan).unwrap().on(day).unwrap().get(),
        8
    );

    plan_update(&mut tenant, root, plan, PlanUpdate::OwnHours(true)).unwrap();
    plan_update(
        &mut tenant,
        root,
        plan,
        PlanUpdate::Availability(holiday(day)),
    )
    .unwrap();
    assert!(tenant.plan_calendar(&plan).is_none());
    assert!(tenant.plan_calendar(&other).is_some());
    tenant.refresh_calendars(from, until);
    assert_eq!(
        tenant.plan_calendar(&plan).unwrap().on(day).unwrap().get(),
        0
    );

    add_task(&mut tenant, root, plan).unwrap();
    assert!(tenant.plan_calendar(&plan).is_some());
    let remove = TenantUpdateType::Plan(PlanTenantUpdate::Remove(plan));
    apply(&mut tenant, root, remove).unwrap();
    assert!(tenant.plan_calendar(&plan).is_none());
}
// }}}

// the_last_admin_cannot_be_demoted_or_removed {{{
#[test]
fn the_last_admin_cannot_be_demoted_or_removed() {
    let (mut tenant, root) = new_tenant();
    let alice = add_user(&mut tenant, root, Role::Member);
    let role = |id, role| {
        TenantUpdateType::User(Crud::Update(TenantLoginUserPatch {
            id,
            role: Some(role),
            ..Default::default()
        }))
    };
    assert!(apply(&mut tenant, root, role(root, Role::Member)).is_err());
    assert_eq!(tenant.users()[&root].role(), Role::Admin);
    let remove = TenantUpdateType::User(Crud::Remove(root));
    assert!(apply(&mut tenant, root, remove).is_err());

    // with a second admin either can step down
    apply(&mut tenant, root, role(alice, Role::Admin)).unwrap();
    apply(&mut tenant, root, role(root, Role::Member)).unwrap();
    let remove = TenantUpdateType::User(Crud::Remove(root));
    apply(&mut tenant, alice, remove).unwrap();
}
// }}}

// no_two_users_have_the_same_email {{{
#[test]
fn no_two_users_have_the_same_email() {
    let (mut tenant, root) = new_tenant();
    let alice = add_user(&mut tenant, root, Role::Member);
    let email = |id, email: &str| {
        TenantUpdateType::User(Crud::Update(TenantLoginUserPatch {
            id,
            email: Some(email.to_string()),
            ..Default::default()
        }))
    };
    // a member cannot take the admin's email, however it is written
    let taken = email(alice, " ROOT@localhost ");
    assert!(apply(&mut tenant, alice, taken).is_err());
    assert_eq!(
        tenant.users()[&alice].email(),
        format!("{alice}@example.com")
    );
    let new = NewTenantLoginUser {
        id: Uuid::new_v4(),
        name: "Bob".to_string(),
        email: "Root@Localhost".to_string(),
        role: Role::Member,
    };
    assert!(apply(&mut tenant, root, TenantUpdateType::User(Crud::Add(new))).is_err());
    assert_eq!(tenant.users().len(), 2);
    // keeping your own email, or changing its case, is fine
    apply(&mut tenant, root, email(root, "Root@localhost")).unwrap();
    apply(&mut tenant, alice, email(alice, "alice@example.com")).unwrap();
}
// }}}

// helpers {{{
fn add_task_for_placeholder(tenant: &mut Tenant, actor: Uuid, plan: ShortId) -> Uuid {
    let id = Uuid::new_v4();
    let new = NewTask {
        id,
        name: "Task".to_string(),
        parent: Parent::Plan,
    };
    plan_update(tenant, actor, plan, PlanUpdate::Task(Crud::Add(new))).unwrap();
    let patch = task_patch(id, |p| {
        p.allocations = Some(vec![Allocation::new(Worker::Placeholder, 4)]);
    });
    plan_update(tenant, actor, plan, PlanUpdate::Task(Crud::Update(patch))).unwrap();
    id
}

fn task_patch(id: Uuid, change: impl FnOnce(&mut TaskPatch)) -> TaskPatch {
    let mut patch = TaskPatch {
        id,
        name: None,
        parent: None,
        duration: None,
        time_constraint: None,
        dependencies: None,
        allocations: None,
        affinities: None,
        actual_workers: None,
        persistent_state: None,
    };
    change(&mut patch);
    patch
}

fn start(task: Uuid) -> TaskPatch {
    task_patch(task, |p| {
        p.persistent_state = Some(PersistentState {
            status: Status::InProgress,
            actual_start_date: None,
            actual_end_date: None,
        });
    })
}

fn scheduled_for(task: Uuid, plan: ShortId, people: &[(Uuid, Assignee)]) -> TenantVolatileState {
    let state = task::VolatileState {
        date_range: DateRange::new(
            NaiveDate::from_ymd_opt(2024, 1, 1).unwrap(),
            NaiveDate::from_ymd_opt(2024, 1, 5).unwrap(),
        )
        .unwrap(),
        assignments: HashMap::new(),
        workers: people.iter().cloned().collect(),
    };
    let mut plan_state = PlanVolatileState::default();
    plan_state.tasks.insert(task, state);
    TenantVolatileState::from_plans(HashMap::from([(plan, plan_state)]))
}

fn started_update(plan: ShortId, patch: TaskPatch) -> TenantUpdateType {
    let update = PlanUpdate::Task(Crud::Update(patch));
    TenantUpdateType::Plan(PlanTenantUpdate::Update(plan, Box::new(update)))
}
// }}}

// starting_a_task_records_the_people_last_scheduled_for_it {{{
#[test]
fn starting_a_task_records_the_people_last_scheduled_for_it() {
    let (mut tenant, root) = new_tenant();
    let bob = add_user(&mut tenant, root, Role::Member);
    let plan = add_plan(&mut tenant, root).unwrap();
    let task = add_task_for_placeholder(&mut tenant, root, plan);
    let slot = placeholder_of(&tenant, plan, task);
    let people = [(slot, Assignee::User(bob))];

    // without a stored schedule there is nothing to record
    let mut update = started_update(plan, start(task));
    tenant.fill_defaults(&mut update);
    assert!(recorded_in(&update).is_none());

    tenant.store_schedule(scheduled_for(task, plan, &people));
    let mut update = started_update(plan, start(task));
    tenant.fill_defaults(&mut update);
    apply(&mut tenant, root, update).unwrap();
    let recorded = tenant.plans()[&plan].tasks()[&task]
        .actual_workers()
        .clone();
    assert_eq!(recorded, HashMap::from(people));

    // an update that names people keeps them, and a task with a record keeps it
    tenant.store_schedule(scheduled_for(task, plan, &[(slot, Assignee::Placeholder)]));
    let mut update = started_update(plan, start(task));
    tenant.fill_defaults(&mut update);
    assert!(recorded_in(&update).is_none());

    // set back to not started, it forgets who was recorded
    let unstart = task_patch(task, |p| {
        p.persistent_state = Some(PersistentState {
            status: Status::NotStarted,
            actual_start_date: None,
            actual_end_date: None,
        });
    });
    let mut update = started_update(plan, unstart);
    tenant.fill_defaults(&mut update);
    apply(&mut tenant, root, update).unwrap();
    assert!(
        tenant.plans()[&plan].tasks()[&task]
            .actual_workers()
            .is_empty()
    );
}
// }}}

// starting_a_task_records_people_only_for_workers_it_still_asks_for {{{
#[test]
fn starting_a_task_records_people_only_for_workers_it_still_asks_for() {
    let (mut tenant, root) = new_tenant();
    let bob = add_user(&mut tenant, root, Role::Member);
    let plan = add_plan(&mut tenant, root).unwrap();
    let task = add_task_for_placeholder(&mut tenant, root, plan);
    let slot = placeholder_of(&tenant, plan, task);
    // the last schedule is from when it also asked for bob
    let stale = [
        (Uuid::new_v4(), Assignee::User(bob)),
        (slot, Assignee::Placeholder),
    ];
    tenant.store_schedule(scheduled_for(task, plan, &stale));
    let mut update = started_update(plan, start(task));
    tenant.fill_defaults(&mut update);
    let kept = HashMap::from([(slot, Assignee::Placeholder)]);
    assert_eq!(recorded_in(&update), Some(&kept));
    apply(&mut tenant, root, update).unwrap();
}
// }}}

// recorded_people_must_exist_and_cannot_be_removed {{{
#[test]
fn recorded_people_must_exist_and_cannot_be_removed() {
    let (mut tenant, root) = new_tenant();
    let bob = add_user(&mut tenant, root, Role::Member);
    let plan = add_plan(&mut tenant, root).unwrap();
    let task = add_task_for_placeholder(&mut tenant, root, plan);
    let slot = placeholder_of(&tenant, plan, task);
    let record = |who| {
        started_update(
            plan,
            task_patch(task, |p| {
                p.actual_workers = Some(HashMap::from([(slot, who)]));
            }),
        )
    };
    let ghost = record(Assignee::User(Uuid::new_v4()));
    assert!(apply(&mut tenant, root, ghost).is_err());

    apply(&mut tenant, root, record(Assignee::User(bob))).unwrap();
    let remove = TenantUpdateType::User(Crud::Remove(bob));
    assert!(apply(&mut tenant, root, remove).is_err());

    apply(&mut tenant, root, record(Assignee::Placeholder)).unwrap();
    let remove = TenantUpdateType::User(Crud::Remove(bob));
    apply(&mut tenant, root, remove).unwrap();
}
// }}}

// recorded_in {{{
fn placeholder_of(tenant: &Tenant, plan: ShortId, task: Uuid) -> Uuid {
    tenant.plans()[&plan].tasks()[&task]
        .allocation_of(&Worker::Placeholder)
        .unwrap()
}

fn recorded_in(update: &TenantUpdateType) -> Option<&HashMap<Uuid, Assignee>> {
    let TenantUpdateType::Plan(PlanTenantUpdate::Update(_, inner)) = update else {
        panic!("expected a plan update");
    };
    match &**inner {
        PlanUpdate::Task(Crud::Update(patch)) => patch.actual_workers.as_ref(),
        _ => panic!("expected a task update"),
    }
}
// }}}

// the_clock_is_a_tenant_setting_only_admins_move {{{
#[test]
fn the_clock_is_a_tenant_setting_only_admins_move() {
    let (mut tenant, root) = new_tenant();
    let alice = add_user(&mut tenant, root, Role::Member);
    assert_eq!(tenant.today(), d(1));
    assert!(apply(&mut tenant, alice, TenantUpdateType::SetToday(d(5))).is_err());
    assert_eq!(tenant.today(), d(1));
    apply(&mut tenant, root, TenantUpdateType::SetToday(d(5))).unwrap();
    assert_eq!(tenant.today(), d(5));
}
// }}}

// a_public_plan_is_seen_by_everyone_and_joined_but_only_edited_by_its_people {{{
#[test]
fn a_public_plan_is_seen_by_everyone_and_joined_but_only_edited_by_its_people() {
    let (mut tenant, root) = new_tenant();
    let (alice, bob) = (
        add_user(&mut tenant, root, Role::Member),
        add_user(&mut tenant, root, Role::Member),
    );
    let plan = add_plan(&mut tenant, alice).unwrap();
    let join = |who: Uuid| PlanUpdate::User(Crud::Add(NewPlanUser { id: who }));
    // private: hidden from bob, who can neither join nor make it public
    assert!(!tenant.visible_plans(&bob).contains(&plan));
    assert!(plan_update(&mut tenant, bob, plan, join(bob)).is_err());
    assert!(plan_update(&mut tenant, bob, plan, PlanUpdate::Public(true)).is_err());
    // its people make it public
    plan_update(&mut tenant, alice, plan, PlanUpdate::Public(true)).unwrap();
    assert!(tenant.visible_plans(&bob).contains(&plan));
    assert!(tenant.visible_to(&bob).plans().contains_key(&plan));
    // bob sees it but changes nothing in it, and adds nobody else
    assert!(add_task(&mut tenant, bob, plan).is_err());
    let charlie = add_user(&mut tenant, root, Role::Member);
    assert!(plan_update(&mut tenant, bob, plan, join(charlie)).is_err());
    // until he joins
    plan_update(&mut tenant, bob, plan, join(bob)).unwrap();
    add_task(&mut tenant, bob, plan).unwrap();
    // an admin edits any plan without being in it
    plan_update(&mut tenant, alice, plan, PlanUpdate::Public(false)).unwrap();
    assert!(!tenant.visible_plans(&charlie).contains(&plan));
    add_task(&mut tenant, root, plan).unwrap();
}
// }}}

// leaving_a_plan_hands_your_work_to_placeholders {{{
#[test]
fn leaving_a_plan_hands_your_work_to_placeholders() {
    let (mut tenant, root) = new_tenant();
    let alice = add_user(&mut tenant, root, Role::Member);
    let plan = add_plan(&mut tenant, root).unwrap();
    plan_update(
        &mut tenant,
        root,
        plan,
        PlanUpdate::User(Crud::Add(NewPlanUser { id: alice })),
    )
    .unwrap();
    // new tasks were hers
    let default = PlanUpdate::SchedulerData(PlanSchedulerDataPatch {
        default_worker: Some(DefaultWorker::Chosen(Worker::User(alice))),
        ..Default::default()
    });
    plan_update(&mut tenant, root, plan, default).unwrap();
    let hours = |h: u8| Workload::new_const(h);
    let task = |tenant: &mut Tenant, workers: Vec<Allocation>| {
        let id = Uuid::new_v4();
        let new = NewTask {
            id,
            name: "Task".to_string(),
            parent: Parent::Plan,
        };
        plan_update(tenant, root, plan, PlanUpdate::Task(Crud::Add(new))).unwrap();
        let patch = task_patch(id, |p| p.allocations = Some(workers));
        plan_update(tenant, root, plan, PlanUpdate::Task(Crud::Update(patch))).unwrap();
        id
    };
    let hers = Allocation::new(Worker::User(alice), 6);
    let alone = task(&mut tenant, vec![hers.clone()]);
    let other = Allocation::new(Worker::Placeholder, 2);
    let shared = task(&mut tenant, vec![hers.clone(), other.clone()]);
    // she was recorded working the first
    let record = task_patch(alone, |p| {
        p.actual_workers = Some(HashMap::from([(hers.id, Assignee::User(alice))]));
    });
    plan_update(
        &mut tenant,
        root,
        plan,
        PlanUpdate::Task(Crud::Update(record)),
    )
    .unwrap();
    // she leaves of her own accord
    plan_update(
        &mut tenant,
        alice,
        plan,
        PlanUpdate::User(Crud::Remove(alice)),
    )
    .unwrap();
    let tasks = tenant.plans()[&plan].tasks();
    assert!(!tenant.plans()[&plan].users().contains_key(&alice));
    let handed = Allocation {
        worker: Worker::Placeholder,
        ..hers
    };
    assert_eq!(tasks[&alone].allocations(), std::slice::from_ref(&handed));
    assert_eq!(handed.hours, hours(6));
    // who did it stays on record, on the placeholder's row
    assert_eq!(
        tasks[&alone].actual_workers(),
        &HashMap::from([(hers.id, Assignee::User(alice))])
    );
    // a task that asked for a placeholder already has two
    assert_eq!(tasks[&shared].allocations(), [handed, other]);
    // new tasks are placeholders' too, and stay so if she comes back
    let defaults = tenant.plans()[&plan].scheduler_data();
    assert_eq!(defaults.default_worker(), &DefaultWorker::Placeholder);
    plan_update(
        &mut tenant,
        root,
        plan,
        PlanUpdate::User(Crud::Add(NewPlanUser { id: alice })),
    )
    .unwrap();
    let defaults = tenant.plans()[&plan].scheduler_data();
    assert_eq!(defaults.default_worker(), &DefaultWorker::Placeholder);
}
// }}}

// a_plans_groups_bring_in_their_people_and_those_below {{{
#[test]
fn a_plans_groups_bring_in_their_people_and_those_below() {
    let (mut tenant, root) = new_tenant();
    let alice = add_user(&mut tenant, root, Role::Member);
    let bob = add_user(&mut tenant, root, Role::Member);
    let carol = add_user(&mut tenant, root, Role::Member);
    let team = add_group(&mut tenant, root, None, &[alice]).unwrap();
    let below = add_group(&mut tenant, root, Some(team), &[bob]).unwrap();
    let plan = add_plan(&mut tenant, root).unwrap();
    let member = |tenant: &Tenant, who: Uuid| {
        let users = tenant.plans()[&plan].users();
        users.get(&who).map(|u| (u.explicit(), u.enrolled()))
    };
    // a group the tenant does not have is refused
    let missing = PlanUpdate::Group(Uuid::new_v4(), true);
    assert!(plan_update(&mut tenant, root, plan, missing).is_err());
    plan_update(&mut tenant, root, plan, PlanUpdate::Group(team, true)).unwrap();
    assert_eq!(member(&tenant, alice), Some((false, true)));
    assert_eq!(member(&tenant, bob), Some((false, true)));
    assert_eq!(member(&tenant, carol), None);
    // the plan's maker was added by name, and is in no group
    assert_eq!(member(&tenant, root), Some((true, false)));
    assert!(tenant.member_of(&plan, &bob));
    // someone put in a group below later is brought in too
    let patch = TenantUserGroupPatch {
        id: below,
        users: Some(HashSet::from([bob, carol])),
        ..Default::default()
    };
    apply(
        &mut tenant,
        root,
        TenantUpdateType::UserGroup(Crud::Update(patch)),
    )
    .unwrap();
    assert_eq!(member(&tenant, carol), Some((false, true)));
    // a group is not deleted while a plan takes it in itself
    plan_update(&mut tenant, root, plan, PlanUpdate::Group(below, true)).unwrap();
    let remove = TenantUpdateType::UserGroup(Crud::Remove(below));
    assert!(apply(&mut tenant, root, remove.clone()).is_err());
    plan_update(&mut tenant, root, plan, PlanUpdate::Group(below, false)).unwrap();
    // its people are still in through the group above
    assert_eq!(member(&tenant, carol), Some((false, true)));
    // nobody in through a group leaves by name; joining by name keeps them without it
    assert!(plan_update(&mut tenant, alice, plan, PlanUpdate::leave(alice)).is_err());
    plan_update(&mut tenant, alice, plan, PlanUpdate::join(alice)).unwrap();
    assert_eq!(member(&tenant, alice), Some((true, true)));
    assert!(plan_update(&mut tenant, alice, plan, PlanUpdate::join(alice)).is_err());
    // bob has work, which goes to placeholders when the group goes
    let task = add_task_for_placeholder(&mut tenant, root, plan);
    let his = Allocation::new(Worker::User(bob), 4);
    let patch = task_patch(task, |p| p.allocations = Some(vec![his.clone()]));
    plan_update(
        &mut tenant,
        root,
        plan,
        PlanUpdate::Task(Crud::Update(patch)),
    )
    .unwrap();
    plan_update(&mut tenant, root, plan, PlanUpdate::Group(team, false)).unwrap();
    assert_eq!(member(&tenant, bob), None);
    assert_eq!(member(&tenant, carol), None);
    assert_eq!(member(&tenant, alice), Some((true, false)));
    let handed = Allocation {
        worker: Worker::Placeholder,
        ..his
    };
    let tasks = tenant.plans()[&plan].tasks();
    assert_eq!(tasks[&task].allocations(), [handed]);
    // and with no plan taking it in, it can be deleted
    apply(&mut tenant, root, remove).unwrap();
}
// }}}

// leaving_by_name_keeps_someone_in_through_a_group_and_their_work {{{
#[test]
fn leaving_by_name_keeps_someone_in_through_a_group_and_their_work() {
    let (mut tenant, root) = new_tenant();
    let alice = add_user(&mut tenant, root, Role::Member);
    let plan = add_plan(&mut tenant, root).unwrap();
    plan_update(&mut tenant, root, plan, PlanUpdate::join(alice)).unwrap();
    let task = add_task_for_placeholder(&mut tenant, root, plan);
    let hers = vec![Allocation::new(Worker::User(alice), 4)];
    let patch = task_patch(task, |p| p.allocations = Some(hers.clone()));
    plan_update(
        &mut tenant,
        root,
        plan,
        PlanUpdate::Task(Crud::Update(patch)),
    )
    .unwrap();
    let group = add_group(&mut tenant, root, None, &[alice]).unwrap();
    plan_update(&mut tenant, root, plan, PlanUpdate::Group(group, true)).unwrap();
    let users = tenant.plans()[&plan].users();
    assert!(users[&alice].explicit() && users[&alice].enrolled());
    plan_update(&mut tenant, alice, plan, PlanUpdate::leave(alice)).unwrap();
    let users = tenant.plans()[&plan].users();
    assert!(!users[&alice].explicit() && users[&alice].enrolled());
    assert_eq!(tenant.plans()[&plan].tasks()[&task].allocations(), hers);
    // taken out of the group, she is in the plan no more
    let patch = TenantUserGroupPatch {
        id: group,
        users: Some(HashSet::new()),
        ..Default::default()
    };
    apply(
        &mut tenant,
        root,
        TenantUpdateType::UserGroup(Crud::Update(patch)),
    )
    .unwrap();
    assert!(!tenant.member_of(&plan, &alice));
    let allocations = tenant.plans()[&plan].tasks()[&task].allocations();
    assert_eq!(allocations[0].worker, Worker::Placeholder);
}
// }}}

// the_name_and_time_zone_are_settings_only_admins_change {{{
#[test]
fn the_name_and_time_zone_are_settings_only_admins_change() {
    let (mut tenant, root) = new_tenant();
    let alice = add_user(&mut tenant, root, Role::Member);
    let rename = |name: &str| TenantUpdateType::Rename(name.to_string());
    let zone = || TenantUpdateType::SetTimeZone(Some("Europe/London".to_string()));
    assert!(apply(&mut tenant, alice, rename("Mine")).is_err());
    assert!(apply(&mut tenant, alice, zone()).is_err());
    assert!(apply(&mut tenant, root, rename("   ")).is_err());
    assert!(apply(&mut tenant, root, rename(&"n".repeat(81))).is_err());
    assert_eq!(tenant.name(), "Example Tenant");
    apply(&mut tenant, root, rename("  Acme  ")).unwrap();
    apply(&mut tenant, root, zone()).unwrap();
    assert_eq!(
        (tenant.name(), tenant.time_zone()),
        ("Acme", Some("Europe/London"))
    );
    // members see both
    let seen = tenant.visible_to(&alice);
    assert_eq!(
        (seen.name(), seen.time_zone()),
        ("Acme", Some("Europe/London"))
    );
    apply(&mut tenant, root, TenantUpdateType::SetTimeZone(None)).unwrap();
    assert_eq!(tenant.time_zone(), None);
}
// }}}

// people_star_the_plans_they_are_in_for_themselves {{{
#[test]
fn people_star_the_plans_they_are_in_for_themselves() {
    let (mut tenant, root) = new_tenant();
    let member = add_user(&mut tenant, root, Role::Member);
    let plan = add_plan(&mut tenant, root).unwrap();
    // a member outside the plan cannot star it
    let star = |plan, starred| TenantUpdateType::Favourite(plan, starred);
    assert!(apply(&mut tenant, member, star(plan, true)).is_err());

    apply(&mut tenant, root, star(plan, true)).unwrap();
    assert!(tenant.users()[&root].favourites().contains(&plan));
    // the star is theirs alone
    assert!(tenant.users()[&member].favourites().is_empty());
    // and only those who may see the plan see it starred
    let seen = |tenant: &Tenant, by| tenant.visible_to(&by).users()[&root].favourites().len();
    assert_eq!((seen(&tenant, root), seen(&tenant, member)), (1, 0));
    apply(&mut tenant, root, star(plan, false)).unwrap();
    assert!(tenant.users()[&root].favourites().is_empty());

    // removing a plan takes its stars with it
    apply(&mut tenant, root, star(plan, true)).unwrap();
    let remove = TenantUpdateType::Plan(PlanTenantUpdate::Remove(plan));
    apply(&mut tenant, root, remove).unwrap();
    assert!(tenant.users()[&root].favourites().is_empty());
}
// }}}

// nobody_removes_their_own_login {{{
#[test]
fn nobody_removes_their_own_login() {
    let (mut tenant, root) = new_tenant();
    let other = add_user(&mut tenant, root, Role::Admin);
    let remove = |id| TenantUpdateType::User(Crud::Remove(id));
    assert!(apply(&mut tenant, other, remove(other)).is_err());
    assert!(tenant.users().contains_key(&other));
    // another admin can
    apply(&mut tenant, root, remove(other)).unwrap();
    assert!(!tenant.users().contains_key(&other));
}
// }}}
