// modules{{{
use std::collections::HashMap;

use uuid::Uuid;

use crate::{
    common::error::{PlinkoError, PlinkoResult},
    multitenancy::{
        tenant::Tenant,
        user::{NewTenantLoginUser, TenantLoginUser, TenantLoginUserPatch},
        user_group::{NewTenantUserGroup, TenantUserGroup, TenantUserGroupPatch},
    },
    planner::{
        items::task::Assignee,
        resources::tag::{NewTag, Tag, TagPatch},
    },
    traits::entity::Entity,
};
// }}}

// impl Entity for TenantLoginUser {{{
impl Entity<Tenant> for TenantLoginUser {
    type New = NewTenantLoginUser;
    type Patch = TenantLoginUserPatch;

    fn entities(tenant: &Tenant) -> &HashMap<Uuid, Self> {
        &tenant.users
    }
    fn entities_mut(tenant: &mut Tenant) -> &mut HashMap<Uuid, Self> {
        &mut tenant.users
    }
    /// The tenant always keeps an admin, and an email logs in one user only
    fn validate(tenant: &Tenant, id: Uuid) -> PlinkoResult<()> {
        if tenant.admins().next().is_none() {
            return Err(PlinkoError::LastAdmin);
        }
        let user = &tenant.users[&id];
        if let Some(missing) = user.tags().iter().find(|t| !tenant.tags.contains_key(t)) {
            return Err(PlinkoError::ItemDoesNotExist(*missing));
        }
        let email = user.email();
        let mut others = tenant.users.values().filter(|u| *u.id() != id);
        match !tenant.logged && others.any(|u| u.has_email(email)) {
            true => Err(PlinkoError::EmailTaken(email.trim().to_string())),
            false => Ok(()),
        }
    }

    fn in_use(tenant: &Tenant, id: Uuid) -> bool {
        let last_admin = tenant.admins().eq([&id]);
        let recorded = tenant
            .plans
            .values()
            .any(|p| p.recorded_in_use(Assignee::User(id)));
        last_admin
            || recorded
            || tenant.last_spec_editor(&id)
            || tenant.plans.values().any(|p| p.users().contains_key(&id))
            || tenant.user_groups.values().any(|g| g.users().contains(&id))
    }
}
// }}}

// impl Entity for Tag {{{
impl Entity<Tenant> for Tag {
    type New = NewTag;
    type Patch = TagPatch;

    fn entities(tenant: &Tenant) -> &HashMap<Uuid, Self> {
        &tenant.tags
    }
    fn entities_mut(tenant: &mut Tenant) -> &mut HashMap<Uuid, Self> {
        &mut tenant.tags
    }
    /// A collection asks for it
    fn in_use(tenant: &Tenant, id: Uuid) -> bool {
        tenant
            .plans
            .values()
            .any(|p| p.collection_in_use(|c| c.tags.contains(&id)))
    }
}
// }}}

// impl Entity for TenantUserGroup {{{
impl Entity<Tenant> for TenantUserGroup {
    type New = NewTenantUserGroup;
    type Patch = TenantUserGroupPatch;

    fn entities(tenant: &Tenant) -> &HashMap<Uuid, Self> {
        &tenant.user_groups
    }
    fn entities_mut(tenant: &mut Tenant) -> &mut HashMap<Uuid, Self> {
        &mut tenant.user_groups
    }

    fn validate(tenant: &Tenant, id: Uuid) -> PlinkoResult<()> {
        let group = &tenant.user_groups[&id];
        if let Some(missing) = group.users().iter().find(|u| !tenant.users.contains_key(u)) {
            return Err(PlinkoError::ItemDoesNotExist(*missing));
        }
        let mut next = group.parent();
        while let Some(parent) = next {
            if parent == id {
                return Err(PlinkoError::GroupCycle(id));
            }
            next = tenant
                .user_groups
                .get(&parent)
                .ok_or(PlinkoError::ItemDoesNotExist(parent))?
                .parent();
        }
        Ok(())
    }

    fn in_use(tenant: &Tenant, id: Uuid) -> bool {
        tenant
            .plans
            .values()
            .any(|p| p.collection_in_use(|c| c.group == Some(id)) || p.groups().contains(&id))
            || tenant.user_groups.values().any(|g| g.parent() == Some(id))
            || tenant.group_in_spec(&id)
    }
}
// }}}
