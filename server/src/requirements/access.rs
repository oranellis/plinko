//! Who sees a spec and who changes what in it, and the tenant's side of its updates.

// modules {{{
use std::collections::HashSet;

use uuid::Uuid;

use crate::{
    common::{
        crud::Crud,
        error::{PlinkoError, PlinkoResult},
        short_id::ShortId,
    },
    multitenancy::{tenant::Tenant, user::Role},
    requirements::{
        block::{self, Block, BlockKind},
        spec::{Access, Bin, Member, Place, Spec, Who},
        timeline::EventUpdate,
        update::{NewSpec, Scope, SpecTenantUpdate, SpecUpdate},
    },
};
// }}}

/// The plans and specs someone sees, which a change to sends them a snapshot
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub plans: HashSet<ShortId>,
    pub specs: HashSet<ShortId>,
}

// impl Tenant {{{
impl Tenant {
    pub fn seen(&self, user: &Uuid) -> Seen {
        Seen {
            plans: self.visible_plans(user),
            specs: self.visible_specs(user),
        }
    }

    pub fn specs(&self) -> &std::collections::HashMap<ShortId, Spec> {
        &self.specs
    }

    fn is_admin(&self, user: &Uuid) -> bool {
        self.users
            .get(user)
            .is_some_and(|u| u.role() == Role::Admin)
    }

    /// Whether `user` is in `bin`, by name or through a group
    pub fn in_bin(&self, bin: &Bin, user: &Uuid) -> bool {
        bin.users.contains(user)
            || bin
                .groups
                .iter()
                .any(|g| self.group_members(*g).contains(user))
    }

    /// Admins see every spec
    pub fn sees_spec(&self, spec: &Spec, user: &Uuid) -> bool {
        self.is_admin(user)
            || spec.access != Access::Private
            || self.in_bin(&spec.viewers, user)
            || self.in_bin(&spec.editors, user)
    }

    pub fn visible_specs(&self, user: &Uuid) -> HashSet<ShortId> {
        let specs = self.specs.iter();
        let visible = specs.filter(|(_, s)| self.sees_spec(s, user));
        visible.map(|(id, _)| *id).collect()
    }

    /// Edits all of the spec: its settings, levels, bins and events
    pub fn edits_spec(&self, spec: &Spec, user: &Uuid) -> bool {
        self.is_admin(user) || spec.access == Access::Public || self.in_bin(&spec.editors, user)
    }

    /// Makes and changes the items in `place`
    pub fn edits_place(&self, spec: &Spec, place: Place, user: &Uuid) -> bool {
        if self.edits_spec(spec, user) {
            return true;
        }
        let level = spec.level(place.level);
        if level.is_some_and(|l| self.in_bin(&l.editors, user)) {
            return true;
        }
        let groups = spec.groups_around(place).into_iter();
        let mut groups = groups.filter_map(|g| spec.groups.get(&g));
        groups.any(|g| self.in_bin(&g.editors, user))
    }

    /// Changes a requirement or group, for which its owner or the editors of a group count too
    pub fn edits_member(&self, spec: &Spec, member: Member, user: &Uuid) -> bool {
        match member {
            Member::Requirement(id) => spec
                .requirements
                .get(&id)
                .is_some_and(|r| r.owner == Some(*user) || self.edits_place(spec, r.place, user)),
            Member::Group(id) => spec.groups.get(&id).is_some_and(|g| {
                let inside = Place {
                    level: g.place.level,
                    group: Some(id),
                };
                self.edits_place(spec, inside, user)
            }),
        }
    }

    /// Edits any part of the spec, which lets them pin descriptors for it
    pub fn edits_any_of(&self, spec: &Spec, user: &Uuid) -> bool {
        self.edits_spec(spec, user)
            || spec.levels.iter().any(|l| self.in_bin(&l.editors, user))
            || spec.groups.values().any(|g| self.in_bin(&g.editors, user))
            || spec.requirements.values().any(|r| r.owner == Some(*user))
    }

    /// The tenant's side of an update to a spec: who may make it, and what follows
    pub(crate) fn spec_update(
        &mut self,
        actor: Uuid,
        time: chrono::DateTime<chrono::Utc>,
        update: SpecTenantUpdate,
    ) -> PlinkoResult<()> {
        let ctx = crate::requirements::timeline::Context {
            actor,
            time,
            today: self.today(),
            through_event: false,
        };
        match update {
            SpecTenantUpdate::Add(NewSpec { id, name, access }) => {
                if self.specs.contains_key(&id) {
                    return Err(PlinkoError::Generic(format!("spec {id} already exists")));
                }
                let mut spec = Spec::new(id, String::new(), access);
                spec.editors.users.insert(actor);
                spec.apply(SpecUpdate::Rename(name))?;
                self.specs.insert(id, spec);
                Ok(())
            }
            SpecTenantUpdate::Remove(id) => {
                let spec = self.spec(&id)?;
                allow(self.edits_spec(spec, &actor), actor)?;
                self.specs.remove(&id);
                for user in self.users.values_mut() {
                    user.spec_favourites.remove(&id);
                }
                Ok(())
            }
            SpecTenantUpdate::Update(id, update) => {
                let spec = self.spec(&id)?;
                allow(self.may(spec, &actor, &update), actor)?;
                self.check_who(spec, &update)?;
                let spec = self
                    .specs
                    .get_mut(&id)
                    .ok_or(PlinkoError::ItemDoesNotExist(Uuid::nil()))?;
                spec.apply_by(*update, &ctx)?;
                self.tidy_spec(&id);
                Ok(())
            }
        }
    }

    fn spec(&self, id: &ShortId) -> PlinkoResult<&Spec> {
        self.specs
            .get(id)
            .ok_or_else(|| PlinkoError::Generic(format!("spec {id} does not exist")))
    }

    /// Whether `user` may make `update` to `spec`
    fn may(&self, spec: &Spec, user: &Uuid, update: &SpecUpdate) -> bool {
        if !self.sees_spec(spec, user) {
            return false;
        }
        let whole = self.edits_spec(spec, user);
        let place = |p: Place| self.edits_place(spec, p, user);
        let member = |m: Member| self.edits_member(spec, m, user);
        let around = |m: Member| spec.place_of(m).is_some_and(place);
        match update {
            SpecUpdate::Rename(_)
            | SpecUpdate::Describe(_)
            | SpecUpdate::Access(_)
            | SpecUpdate::Bin { .. }
            | SpecUpdate::Level(_) => whole,
            SpecUpdate::Pin(..)
            | SpecUpdate::Event(EventUpdate::Sign(_) | EventUpdate::Unsign(_)) => {
                self.edits_any_of(spec, user)
            }
            // staging needs what the edit itself would, or the whole spec
            SpecUpdate::Event(EventUpdate::Stage { update, .. }) => {
                whole || self.may(spec, user, update)
            }
            SpecUpdate::Event(_) => whole,
            SpecUpdate::Group(Crud::Add(new)) => place(new.place),
            SpecUpdate::Group(Crud::Update(patch)) => match patch.rules {
                Some(_) => whole,
                None => member(Member::Group(patch.id)),
            },
            SpecUpdate::Group(Crud::Remove(id)) => around(Member::Group(*id)),
            SpecUpdate::Requirement(Crud::Add(new)) => place(new.place),
            SpecUpdate::Requirement(Crud::Update(patch)) => member(Member::Requirement(patch.id)),
            SpecUpdate::Requirement(Crud::Remove(id)) => around(Member::Requirement(*id)),
            SpecUpdate::Move { items, to, .. } => place(*to) && items.iter().all(|m| around(*m)),
            SpecUpdate::State(id, _) | SpecUpdate::Evidence(id, _) => {
                member(Member::Requirement(*id))
            }
        }
    }

    /// Only someone who sees the spec goes in a bin or owns a requirement, and in a private spec
    /// a group goes in the bin of a level or group only once it is in the spec's own
    fn check_who(&self, spec: &Spec, update: &SpecUpdate) -> PlinkoResult<()> {
        let exists = |who: Who| match who {
            Who::User(id) => self.users.contains_key(&id),
            Who::Group(id) => self.user_groups.contains_key(&id),
        };
        if let SpecUpdate::Event(EventUpdate::Stage { update, .. }) = update {
            return self.check_who(spec, update);
        }
        match update {
            SpecUpdate::Bin {
                scope,
                who,
                present: true,
                ..
            } => {
                if !exists(*who) {
                    return Err(PlinkoError::ItemDoesNotExist(match who {
                        Who::User(id) | Who::Group(id) => *id,
                    }));
                }
                let below = *scope != Scope::Spec;
                let seen = match who {
                    Who::User(id) => self.sees_spec(spec, id),
                    Who::Group(id) => {
                        spec.access != Access::Private
                            || spec.viewers.groups.contains(id)
                            || spec.editors.groups.contains(id)
                    }
                };
                match below && !seen {
                    true => Err("only someone who sees the spec goes in a bin".into()),
                    false => Ok(()),
                }
            }
            SpecUpdate::Requirement(Crud::Update(patch)) => {
                if let Some(Some(owner)) = patch.owner
                    && !self.sees_spec(spec, &owner)
                {
                    return Err("only someone who sees the spec owns a requirement".into());
                }
                match &patch.info {
                    Some(info) => self.check_blocks(spec, info),
                    None => Ok(()),
                }
            }
            SpecUpdate::Evidence(_, blocks) => self.check_blocks(spec, blocks),
            _ => Ok(()),
        }
    }

    /// Someone who no longer sees a spec leaves its bins and is swapped for a placeholder
    /// People in blocks see the spec, and work in them is in a plan that has it
    fn check_blocks(&self, spec: &Spec, blocks: &[Block]) -> PlinkoResult<()> {
        if block::people(blocks).any(|p| !self.sees_spec(spec, &p)) {
            return Err("only someone who sees the spec is listed on it".into());
        }
        for work in block::work(blocks) {
            let found = self
                .plans()
                .get(&work.plan)
                .is_some_and(|plan| plan.node(&work.node).is_some());
            if !found {
                return Err(PlinkoError::ItemDoesNotExist(work.node));
            }
        }
        Ok(())
    }

    pub(crate) fn tidy_spec(&mut self, id: &ShortId) {
        let Some(spec) = self.specs.get(id) else {
            return;
        };
        let private = spec.access == Access::Private;
        let spec_groups: HashSet<Uuid> = spec
            .viewers
            .groups
            .iter()
            .chain(&spec.editors.groups)
            .copied()
            .collect();
        let users: Vec<Uuid> = self.users.keys().copied().collect();
        let seeing: HashSet<Uuid> = users
            .into_iter()
            .filter(|u| self.sees_spec(spec, u))
            .collect();
        let existing: HashSet<Uuid> = self.users.keys().copied().collect();
        let tidy_bin = |bin: &mut Bin| {
            bin.users
                .retain(|u| existing.contains(u) && seeing.contains(u));
            bin.groups.retain(|g| !private || spec_groups.contains(g));
        };
        let groups = self.user_groups.keys().copied().collect::<HashSet<_>>();
        let Some(spec) = self.specs.get_mut(id) else {
            return;
        };
        for level in &mut spec.levels {
            tidy_bin(&mut level.editors);
            level.editors.groups.retain(|g| groups.contains(g));
        }
        for group in spec.groups.values_mut() {
            tidy_bin(&mut group.editors);
            group.editors.groups.retain(|g| groups.contains(g));
        }
        for bin in [&mut spec.viewers, &mut spec.editors] {
            bin.users.retain(|u| existing.contains(u));
            bin.groups.retain(|g| groups.contains(g));
        }
        for requirement in spec.requirements.values_mut() {
            if requirement.owner.is_some_and(|o| !seeing.contains(&o)) {
                requirement.owner = None;
            }
            // someone who no longer sees it leaves a placeholder in their place
            for blocks in [&mut requirement.info, &mut requirement.evidence] {
                for block in blocks.iter_mut() {
                    if let BlockKind::People(people) = &mut block.kind {
                        for person in people.iter_mut() {
                            if person.who.is_some_and(|w| !seeing.contains(&w)) {
                                person.who = None;
                            }
                        }
                    }
                }
            }
        }
    }

    /// After a change of people or groups, which can change who sees any spec
    pub(crate) fn tidy_specs(&mut self) {
        let mut ids: Vec<ShortId> = self.specs.keys().copied().collect();
        ids.sort();
        for id in ids {
            self.tidy_spec(&id);
        }
    }

    /// The last editor named in a spec's bin is kept, as nobody else could change it
    pub(crate) fn last_spec_editor(&self, user: &Uuid) -> bool {
        self.specs.values().any(|s| {
            s.editors.groups.is_empty()
                && s.editors.users.len() == 1
                && s.editors.users.contains(user)
        })
    }

    /// A group a spec's bin holds is in use
    pub(crate) fn group_in_spec(&self, group: &Uuid) -> bool {
        self.specs.values().any(|s| {
            let bins = [&s.viewers, &s.editors]
                .into_iter()
                .chain(s.levels.iter().map(|l| &l.editors))
                .chain(s.groups.values().map(|g| &g.editors));
            bins.into_iter().any(|b| b.groups.contains(group))
        })
    }

    /// The specs an update can change, whose history it adds to
    pub fn specs_touched(
        &self,
        update: &crate::multitenancy::tenant_update::TenantUpdateType,
    ) -> Vec<ShortId> {
        use crate::multitenancy::tenant_update::TenantUpdateType as T;
        match update {
            T::Spec(update) => vec![update.spec()],
            T::User(_) | T::UserGroup(_) => {
                let mut all: Vec<ShortId> = self.specs.keys().copied().collect();
                all.sort();
                all
            }
            // taking out a plan's items takes them out of the work of requirements
            T::Plan(update) => {
                let plan = match update {
                    crate::multitenancy::tenant_update::PlanTenantUpdate::Remove(id)
                    | crate::multitenancy::tenant_update::PlanTenantUpdate::Update(id, _) => *id,
                    _ => return Vec::new(),
                };
                let mut found: Vec<ShortId> = self
                    .specs
                    .values()
                    .filter(|s| s.work().any(|w| w.plan == plan))
                    .map(|s| s.id)
                    .collect();
                found.sort();
                found
            }
            _ => Vec::new(),
        }
    }

    /// Takes work that is gone out of every requirement
    pub(crate) fn tidy_work(&mut self) {
        let plans = self.plans();
        let gone: HashSet<crate::requirements::block::Work> = self
            .specs
            .values()
            .flat_map(|s| s.work().collect::<Vec<_>>())
            .filter(|w| plans.get(&w.plan).is_none_or(|p| p.node(&w.node).is_none()))
            .collect();
        if gone.is_empty() {
            return;
        }
        for spec in self.specs.values_mut() {
            for requirement in spec.requirements.values_mut() {
                for blocks in [&mut requirement.info, &mut requirement.evidence] {
                    for block in blocks.iter_mut() {
                        if let BlockKind::Work(work) = &mut block.kind {
                            work.retain(|w| !gone.contains(w));
                        }
                    }
                }
            }
        }
    }
}
// }}}

// allow {{{
fn allow(permitted: bool, actor: Uuid) -> PlinkoResult<()> {
    permitted.then_some(()).ok_or(PlinkoError::Forbidden(actor))
}
// }}}
