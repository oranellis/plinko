use chrono::NaiveDate;
use plinko::{
    example,
    multitenancy::user::{Role, TenantLoginUser},
    planner::items::task::Status,
    scheduler,
    store::Store,
};

#[test]
fn the_rover_example_is_made_as_logged_updates_that_load_again() {
    let admin = TenantLoginUser::new(
        "Admin".to_string(),
        "admin@example.com".to_string(),
        Role::Admin,
    );
    // a Monday and a Saturday, as the days worked fall differently
    for (y, m, d) in [(2026, 12, 7), (2026, 12, 5)] {
        let store = Store::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(y, m, d).unwrap();
        example::rover(&store, "Rover".to_string(), admin.clone(), "pw", today).unwrap();
        let (mut tenant, _) = store.load().unwrap();
        assert_eq!(tenant.today(), today);
        assert_eq!(store.verify_history().unwrap(), Ok(()));
        let spec = tenant.specs().values().next().unwrap();
        assert!(store.spec_history(spec.id()).unwrap().len() > 50);
        let done: Vec<&str> = spec
            .events()
            .iter()
            .filter(|e| e.completed().is_some())
            .map(|e| e.name())
            .collect();
        assert_eq!(done, vec!["SRR", "PDR"]);
        let cdr = spec.events().iter().find(|e| e.name() == "CDR").unwrap();
        assert_eq!(cdr.staged().len(), 2);
        assert_eq!(spec.levels().len(), 3);
        assert_eq!(tenant.plans().len(), 2);
        let completed = tenant
            .plans()
            .values()
            .flat_map(|p| p.tasks().values())
            .filter(|t| t.persistent_state().status == Status::Completed)
            .count();
        assert_eq!(completed, 6);
        scheduler::schedule(&mut tenant);
        assert!(tenant.schedule().is_some());
    }
}
