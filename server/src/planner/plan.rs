// modules{{{
use crate::helpers::double_option;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

use chrono::NaiveDate;
use uuid::Uuid;

use crate::{
    availability::rule_set::RuleSet,
    availability::workload::Workload,
    common::crud::Crud,
    common::{
        error::{PlinkoError, PlinkoResult},
        short_id::ShortId,
    },
    planner::items::{
        dependency::PlanNode,
        milestone::{Milestone, NewMilestone},
        parent::Parent,
        plan_buffer::PlanBuffer,
        plan_delay::PlanDelay,
        task::{Assignee, Collection, Task, Worker},
        task_group::TaskGroup,
    },
    planner::resources::{
        affinity::{Affinity, ItemAffinities},
        data_block::DataBlock,
        target::Target,
        user::PlanUserData,
    },
    planner::{graph, plan_entity::PlanItem, plan_update::PlanUpdate},
    traits::{entity::Entity, patch::Patchable},
};
// }}}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    id: ShortId,
    name: String,
    pub(super) tasks: HashMap<Uuid, Task>,
    pub(super) task_groups: HashMap<Uuid, TaskGroup>,
    pub(super) milestones: HashMap<Uuid, Milestone>,
    pub(super) plan_buffers: HashMap<Uuid, PlanBuffer>,
    pub(super) plan_delays: HashMap<Uuid, PlanDelay>,
    pub(super) users: HashMap<Uuid, PlanUserData>,
    pub(super) affinities: HashMap<Uuid, Affinity>,
    pub(super) targets: HashMap<Uuid, Target>,
    /// Its own hours, kept while it follows the tenant's to be used again
    own_hours: RuleSet<Workload>,
    follows_tenant: bool,
    scheduler_data: PlanSchedulerData,
    /// Shown to everyone in the tenant, who can look at it and join it, not only its people
    public: bool,
    /// Tenant groups whose people, and the people of the groups below them, are in the plan
    #[serde(default)]
    groups: HashSet<Uuid>,
}

// impl Plan{{{
impl From<NewPlan> for Plan {
    fn from(new: NewPlan) -> Self {
        Self {
            id: new.id,
            name: new.name,
            tasks: HashMap::new(),
            task_groups: HashMap::new(),
            milestones: HashMap::new(),
            plan_buffers: HashMap::new(),
            plan_delays: HashMap::new(),
            users: HashMap::new(),
            affinities: HashMap::new(),
            targets: HashMap::new(),
            own_hours: RuleSet::default(),
            follows_tenant: true,
            scheduler_data: PlanSchedulerData::default(),
            public: new.public,
            groups: HashSet::new(),
        }
    }
}

impl Plan {
    pub fn id(&self) -> &ShortId {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn public(&self) -> bool {
        self.public
    }

    /// Someone leaving the plan leaves their work to placeholders, records and all, and a plan
    /// that gave them new tasks gives placeholders instead
    fn unassign(&mut self, user: Uuid) {
        if self.scheduler_data.default_worker == DefaultWorker::Chosen(Worker::User(user)) {
            self.scheduler_data.default_worker = DefaultWorker::Placeholder;
        }
        let mut ids: Vec<Uuid> = self.tasks.keys().copied().collect();
        ids.sort();
        for id in ids {
            if let Some(task) = self.tasks.get_mut(&id) {
                task.hand_to_placeholder(&Worker::User(user));
            }
        }
    }

    /// The affinities of a task, delay or buffer
    pub fn item_affinities(&self, node: PlanNode) -> Option<&ItemAffinities> {
        match node {
            PlanNode::Task(id) => Some(self.tasks.get(&id)?.affinities()),
            PlanNode::PlanDelay(id) => Some(self.plan_delays.get(&id)?.affinities()),
            PlanNode::PlanBuffer(id) => Some(self.plan_buffers.get(&id)?.affinities()),
            PlanNode::Milestone(_) | PlanNode::TaskGroup(_) => None,
        }
    }

    pub fn tasks(&self) -> &HashMap<Uuid, Task> {
        &self.tasks
    }

    pub fn task_groups(&self) -> &HashMap<Uuid, TaskGroup> {
        &self.task_groups
    }

    pub fn plan_buffers(&self) -> &HashMap<Uuid, PlanBuffer> {
        &self.plan_buffers
    }

    pub fn plan_delays(&self) -> &HashMap<Uuid, PlanDelay> {
        &self.plan_delays
    }

    pub fn milestones(&self) -> &HashMap<Uuid, Milestone> {
        &self.milestones
    }

    pub fn users(&self) -> &HashMap<Uuid, PlanUserData> {
        &self.users
    }

    /// The tenant groups it takes in, see `Plan::enrol`
    pub fn groups(&self) -> &HashSet<Uuid> {
        &self.groups
    }

    /// Takes in `people`, the members of its groups as they are now. Anyone no longer in one
    /// leaves unless added by name, their work going to placeholders as when they leave.
    pub(crate) fn enrol(&mut self, people: &HashSet<Uuid>) {
        let mut ids: Vec<Uuid> = self.users.keys().chain(people).copied().collect();
        ids.sort();
        ids.dedup();
        for id in ids {
            let now = people.contains(&id);
            match self.users.get_mut(&id) {
                None => {
                    self.users.insert(id, PlanUserData::by_group());
                }
                Some(user) if now || user.explicit() => user.set_enrolled(now),
                Some(_) => self.leave(id),
            }
        }
    }

    fn leave(&mut self, user: Uuid) {
        self.unassign(user);
        self.users.remove(&user);
    }

    pub fn affinities(&self) -> &HashMap<Uuid, Affinity> {
        &self.affinities
    }

    /// No targets means the whole plan's end is the target
    pub fn targets(&self) -> &HashMap<Uuid, Target> {
        &self.targets
    }

    /// Availability of placeholder users
    /// Kept while it follows the tenant's, see `Tenant::plan_hours`
    pub fn own_hours(&self) -> &RuleSet<Workload> {
        &self.own_hours
    }

    pub fn follows_tenant(&self) -> bool {
        self.follows_tenant
    }

    pub(crate) fn set_own_hours(&mut self, hours: RuleSet<Workload>) {
        self.own_hours = hours;
    }

    pub fn scheduler_data(&self) -> &PlanSchedulerData {
        &self.scheduler_data
    }

    pub fn task_allows_day(&self, task: &Uuid, day: NaiveDate) -> Option<bool> {
        let task = self.tasks.get(task)?;
        let mut affinities = task
            .affinities()
            .ids()
            .filter_map(|a| self.affinities.get(&a));
        Some(affinities.all(|a| a.allows(day)))
    }

    pub fn ensure_node_exists(&self, node: &PlanNode) -> PlinkoResult<()> {
        let (id, exists) = match node {
            PlanNode::Task(id) => (id, self.tasks.contains_key(id)),
            PlanNode::Milestone(id) => (id, self.milestones.contains_key(id)),
            PlanNode::PlanBuffer(id) => (id, self.plan_buffers.contains_key(id)),
            PlanNode::PlanDelay(id) => (id, self.plan_delays.contains_key(id)),
            PlanNode::TaskGroup(id) => (id, self.task_groups.contains_key(id)),
        };
        exists
            .then_some(())
            .ok_or(PlinkoError::ItemDoesNotExist(*id))
    }

    /// A person asked for is in the plan. What a collection asks for is the tenant's, checked
    /// there, see `Tenant::missing_for`.
    fn ensure_worker_exists(&self, worker: &Worker) -> PlinkoResult<()> {
        let (id, exists) = match worker {
            Worker::User(id) => (id, self.users.contains_key(id)),
            Worker::Placeholder | Worker::Collection(_) => return Ok(()),
        };
        exists
            .then_some(())
            .ok_or(PlinkoError::ItemDoesNotExist(*id))
    }

    fn validate_parent(&self, id: Uuid, parent: Parent) -> PlinkoResult<()> {
        let mut next = parent;
        while let Parent::Node(group) = next {
            if group == id {
                return Err(PlinkoError::GroupCycle(id));
            }
            next = self
                .task_groups
                .get(&group)
                .ok_or(PlinkoError::ItemDoesNotExist(group))?
                .parent();
        }
        Ok(())
    }

    pub(super) fn validate_item<T: PlanItem>(&self, id: Uuid) -> PlinkoResult<()> {
        let item = T::entities(self)
            .get(&id)
            .ok_or(PlinkoError::ItemDoesNotExist(id))?;
        self.validate_parent(id, item.parent())?;
        for node in item.dependencies() {
            self.ensure_node_exists(node)?;
        }
        item.workers()
            .iter()
            .try_for_each(|w| self.ensure_worker_exists(w))?;
        for affinity in item.affinities() {
            if !self.affinities.contains_key(&affinity) {
                return Err(PlinkoError::ItemDoesNotExist(affinity));
            }
        }
        match graph::has_cycle_through(self, T::node(id)) {
            true => Err(PlinkoError::DependencyCycle(id)),
            false => Ok(()),
        }
    }

    fn node_depended_on<T: PlanItem>(&self, node: PlanNode) -> bool {
        T::entities(self)
            .values()
            .any(|i| i.dependencies().contains(&node))
    }

    fn has_members<T: PlanItem>(&self, group: Uuid) -> bool {
        let parent = Parent::Node(group);
        T::entities(self).values().any(|i| i.parent() == parent)
    }

    pub(super) fn node_in_use(&self, node: PlanNode) -> bool {
        let is_group_with_members = match node {
            PlanNode::TaskGroup(id) => {
                self.has_members::<Task>(id)
                    || self.has_members::<Milestone>(id)
                    || self.has_members::<PlanBuffer>(id)
                    || self.has_members::<PlanDelay>(id)
                    || self.has_members::<TaskGroup>(id)
            }
            _ => false,
        };
        is_group_with_members
            || self.targets.values().any(|t| t.node() == node)
            || self.node_depended_on::<Task>(node)
            || self.node_depended_on::<Milestone>(node)
            || self.node_depended_on::<PlanBuffer>(node)
            || self.node_depended_on::<PlanDelay>(node)
            || self.node_depended_on::<TaskGroup>(node)
    }

    /// Recorded work keeps a person from being removed
    pub(crate) fn recorded_in_use(&self, who: Assignee) -> bool {
        let recorded = |t: &Task| t.actual_workers().values().any(|a| *a == who);
        self.tasks.values().any(recorded)
    }

    pub(super) fn worker_in_use(&self, worker: Worker) -> bool {
        self.tasks
            .values()
            .any(|t| t.allocations().iter().any(|a| a.worker == worker))
    }

    /// A task asks for a collection that `matches`
    pub(crate) fn collection_in_use(&self, matches: impl Fn(&Collection) -> bool) -> bool {
        self.tasks.values().any(|t| {
            t.allocations()
                .iter()
                .any(|a| matches!(&a.worker, Worker::Collection(c) if matches(c)))
        })
    }

    /// Updates dropping the dependencies that `update` made redundant
    /// See `graph::would_loop`; for checking a draft without copying the plan
    pub fn would_loop(&self, changes: &[(PlanNode, Parent, Vec<PlanNode>)]) -> bool {
        graph::would_loop(self, changes)
    }

    pub fn simplifications(&self, update: &PlanUpdate) -> Vec<PlanUpdate> {
        let Some(touched) = update.rewires() else {
            return Vec::new();
        };
        graph::simplified(self, touched)
            .into_iter()
            .map(|(node, kept)| PlanUpdate::set_dependencies(node, kept))
            .collect()
    }

    pub fn apply_update(&mut self, u: PlanUpdate) -> PlinkoResult<()> {
        match u {
            PlanUpdate::Task(update) => {
                Task::apply_crud(self, update)?;
                self.forget_removed_defaults();
                Ok(())
            }
            PlanUpdate::TaskGroup(update) => {
                TaskGroup::apply_crud(self, update)?;
                self.forget_removed_defaults();
                Ok(())
            }
            PlanUpdate::Milestone(update) => {
                Milestone::apply_crud(self, update)?;
                self.forget_removed_defaults();
                Ok(())
            }
            PlanUpdate::PlanBuffer(update) => {
                PlanBuffer::apply_crud(self, update)?;
                self.forget_removed_defaults();
                Ok(())
            }
            PlanUpdate::PlanDelay(update) => {
                PlanDelay::apply_crud(self, update)?;
                self.forget_removed_defaults();
                Ok(())
            }
            // someone in through a group only is added by name too, and so stays without it
            PlanUpdate::User(Crud::Add(new)) => match self.users.get_mut(&new.id) {
                Some(user) if !user.explicit() => {
                    user.set_explicit(true);
                    Ok(())
                }
                Some(_) => Err(PlinkoError::ItemExists(new.id)),
                None => PlanUserData::apply_crud(self, Crud::Add(new)),
            },
            // someone in through a group as well stays, and keeps their work
            PlanUpdate::User(Crud::Remove(id)) => match self.users.get_mut(&id) {
                None => Err(PlinkoError::ItemDoesNotExist(id)),
                Some(user) if !user.explicit() => Err(PlinkoError::Generic(
                    "they are in the plan through a group, which only taking the group off ends"
                        .into(),
                )),
                Some(user) if user.enrolled() => {
                    user.set_explicit(false);
                    Ok(())
                }
                Some(_) => {
                    self.leave(id);
                    Ok(())
                }
            },
            PlanUpdate::User(update) => PlanUserData::apply_crud(self, update),
            // who it takes in changes once the tenant, which has the groups, enrols them
            PlanUpdate::Group(id, true) => match self.groups.insert(id) {
                true => Ok(()),
                false => Err(PlinkoError::ItemExists(id)),
            },
            PlanUpdate::Group(id, false) => match self.groups.remove(&id) {
                true => Ok(()),
                false => Err(PlinkoError::ItemDoesNotExist(id)),
            },
            PlanUpdate::Public(public) => {
                self.public = public;
                Ok(())
            }
            PlanUpdate::Target(update) => Target::apply_crud(self, update),
            PlanUpdate::Affinity(update) => Affinity::apply_crud(self, update),
            PlanUpdate::AffinityRules(id, update) => self
                .affinities
                .get_mut(&id)
                .ok_or(PlinkoError::ItemDoesNotExist(id))?
                .apply_rule_update(update),
            PlanUpdate::Data(node, update) => {
                let data = match node {
                    PlanNode::Task(id) => self.tasks.get_mut(&id).map(Task::data_mut),
                    PlanNode::Milestone(id) => {
                        self.milestones.get_mut(&id).map(Milestone::data_mut)
                    }
                    PlanNode::TaskGroup(id) => {
                        self.task_groups.get_mut(&id).map(TaskGroup::data_mut)
                    }
                    PlanNode::PlanBuffer(_) | PlanNode::PlanDelay(_) => {
                        return Err("buffers and delays hold no data blocks".into());
                    }
                };
                let data = data.ok_or_else(|| PlinkoError::ItemDoesNotExist(node.id()))?;
                DataBlock::apply_crud(data, update)
            }
            PlanUpdate::Describe(node, text) => {
                let missing = || PlinkoError::ItemDoesNotExist(node.id());
                let text = text.filter(|t| !t.is_empty());
                match node {
                    PlanNode::Task(id) => {
                        self.tasks
                            .get_mut(&id)
                            .ok_or_else(missing)?
                            .set_description(text);
                    }
                    PlanNode::Milestone(id) => {
                        self.milestones
                            .get_mut(&id)
                            .ok_or_else(missing)?
                            .set_description(text);
                    }
                    PlanNode::TaskGroup(id) => {
                        self.task_groups
                            .get_mut(&id)
                            .ok_or_else(missing)?
                            .set_description(text);
                    }
                    PlanNode::PlanBuffer(_) | PlanNode::PlanDelay(_) => {
                        return Err("buffers and delays have no description".into());
                    }
                }
                Ok(())
            }
            PlanUpdate::Availability(update) if !self.follows_tenant => {
                self.own_hours.apply_update(update)
            }
            PlanUpdate::Availability(_) => {
                Err("the plan follows the tenant's hours; use its own to change them".into())
            }
            PlanUpdate::OwnHours(own) => {
                self.follows_tenant = !own;
                Ok(())
            }
            // the tenant's hours are copied in, which only the tenant has
            PlanUpdate::ResetHours => Err("a plan resets its hours through the tenant".into()),
            PlanUpdate::SchedulerData(patch) => {
                let mut next = self.scheduler_data.clone();
                next.apply_patch(patch)?;
                if let DefaultWorker::Chosen(worker) = &next.default_worker {
                    self.ensure_worker_exists(worker)?;
                }
                if next.defaults_grow(&self.scheduler_data) {
                    self.check_defaults(&next)?;
                }
                self.scheduler_data = next;
                Ok(())
            }
        }
    }

    /// Deleting an item takes it off the defaults rather than being refused
    fn forget_removed_defaults(&mut self) {
        let mut data = std::mem::take(&mut self.scheduler_data);
        data.default_dependencies
            .retain(|n| self.ensure_node_exists(n).is_ok());
        data.default_dependents
            .retain(|n| self.ensure_node_exists(n).is_ok());
        data.default_group = data
            .default_group
            .filter(|g| self.task_groups.contains_key(g));
        self.scheduler_data = data;
    }

    /// Every default must exist, and an item added in the default place must be able to take
    /// all of them at once without a loop
    fn check_defaults(&self, data: &PlanSchedulerData) -> PlinkoResult<()> {
        if let Some(group) = data.default_group
            && !self.task_groups.contains_key(&group)
        {
            return Err(PlinkoError::ItemDoesNotExist(group));
        }
        let (before, after) = (&data.default_dependencies, &data.default_dependents);
        for node in before.iter().chain(after) {
            self.ensure_node_exists(node)?;
        }
        let mut probe = self.clone();
        let id = Uuid::new_v4();
        let node = PlanNode::Milestone(id);
        let new = NewMilestone {
            shared_from: None,
            id,
            name: String::new(),
            parent: data.default_parent(),
        };
        let looped = |_| PlinkoError::DefaultsLoop;
        probe
            .apply_update(PlanUpdate::Milestone(Crud::Add(new)))
            .map_err(looped)?;
        probe
            .apply_update(PlanUpdate::set_dependencies(node, before.clone()))
            .map_err(looped)?;
        for other in after {
            let mut own = probe.get_node_dependencies(&other.id())?.to_vec();
            own.push(node);
            probe
                .apply_update(PlanUpdate::set_dependencies(*other, own))
                .map_err(looped)?;
        }
        Ok(())
    }

    pub fn get_node_dependencies(&self, node: &Uuid) -> PlinkoResult<&[PlanNode]> {
        let node = self
            .node(node)
            .ok_or(PlinkoError::ItemDoesNotExist(*node))?;
        Ok(node.dependencies())
    }

    pub fn get_node_parent(&self, node: &Uuid) -> PlinkoResult<Parent> {
        let node = self
            .node(node)
            .ok_or(PlinkoError::ItemDoesNotExist(*node))?;
        Ok(node.parent())
    }
}
// }}}

// Plan supporting types {{{
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanSchedulerData {
    priority: i32,
    /// What items added in the default place wait for, tried in order
    default_dependencies: Vec<PlanNode>,
    /// What waits for items added in the default place, tried in order
    default_dependents: Vec<PlanNode>,
    /// Where items added at the top level go
    default_group: Option<Uuid>,
    /// Who a new task asks for
    default_worker: DefaultWorker,
}

/// Who a new task asks for, at 4 hours a day
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum DefaultWorker {
    /// Whoever makes it, when they are in the plan, and otherwise a placeholder
    #[default]
    Creator,
    Placeholder,
    /// A person in the plan, or a collection
    Chosen(Worker),
}

#[derive(Clone, Serialize, Deserialize)]
pub struct NewPlan {
    pub id: ShortId,
    pub name: String,
    pub public: bool,
}

// impl PlanSchedulerData{{{
impl PlanSchedulerData {
    pub fn default_dependencies(&self) -> &[PlanNode] {
        &self.default_dependencies
    }

    pub fn default_dependents(&self) -> &[PlanNode] {
        &self.default_dependents
    }

    pub fn default_group(&self) -> Option<Uuid> {
        self.default_group
    }

    pub fn default_worker(&self) -> &DefaultWorker {
        &self.default_worker
    }

    pub fn default_parent(&self) -> Parent {
        self.default_group.map_or(Parent::Plan, Parent::Node)
    }

    /// Taking items off the lists cannot make a loop, so only additions and a new group can
    fn defaults_grow(&self, was: &Self) -> bool {
        let added = |now: &[PlanNode], was: &[PlanNode]| now.iter().any(|n| !was.contains(n));
        added(&self.default_dependencies, &was.default_dependencies)
            || added(&self.default_dependents, &was.default_dependents)
            || self.default_group != was.default_group
    }

    /// Added to each target's priority, positive treats the plan as further behind
    pub fn priority(&self) -> i32 {
        self.priority
    }
}

impl Patchable<PlanSchedulerDataPatch> for PlanSchedulerData {
    fn apply_patch(&mut self, patch: PlanSchedulerDataPatch) -> PlinkoResult<()> {
        crate::traits::patch::take!(self, patch; priority);
        let unique = |nodes: Vec<PlanNode>| {
            let mut seen = HashSet::new();
            nodes.into_iter().filter(|n| seen.insert(*n)).collect()
        };
        crate::traits::patch::take!(self, patch; default_dependencies => unique, default_dependents => unique, default_group);
        if let Some(worker) = patch.default_worker {
            self.default_worker = match worker {
                DefaultWorker::Chosen(Worker::Placeholder) => DefaultWorker::Placeholder,
                DefaultWorker::Chosen(w) => DefaultWorker::Chosen(w.normalised()),
                other => other,
            };
        }
        Ok(())
    }
}
// }}}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlanSchedulerDataPatch {
    pub priority: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_dependencies: Option<Vec<PlanNode>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_dependents: Option<Vec<PlanNode>>,
    /// `Some(None)` clears it
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "double_option"
    )]
    pub default_group: Option<Option<Uuid>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_worker: Option<DefaultWorker>,
}
// }}}
