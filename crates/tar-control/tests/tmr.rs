use tar_control::tck::CognitivePath;
use tar_control::tmr::{ModelCatalog, ModelId, ResourceBudget, ResourceRequirement, Specialist};
use tar_core::{CapabilityId, ModuleId, TarError};

fn specialist(
    model: u16,
    module: u16,
    path: CognitivePath,
    capability: u16,
    memory: u32,
    latency: u32,
    available: bool,
) -> Specialist {
    Specialist {
        model: ModelId(model),
        module: ModuleId(module),
        path,
        capability: CapabilityId(capability),
        needs: ResourceRequirement {
            memory_bytes: memory,
            latency_ms: latency,
        },
        available,
    }
}

fn budget(memory: u32, latency: u32) -> ResourceBudget {
    ResourceBudget {
        available_memory_bytes: memory,
        max_latency_ms: latency,
    }
}

#[test]
fn select_prefers_smallest_memory_then_latency_then_model_id() {
    let mut catalog = ModelCatalog::<4>::new();
    catalog
        .register(specialist(3, 1, CognitivePath::Fast, 10, 100, 9, true))
        .unwrap();
    catalog
        .register(specialist(2, 1, CognitivePath::Fast, 10, 100, 9, true))
        .unwrap();
    catalog
        .register(specialist(1, 1, CognitivePath::Fast, 10, 100, 9, true))
        .unwrap();
    catalog
        .register(specialist(4, 1, CognitivePath::Fast, 10, 50, 20, true))
        .unwrap();
    assert_eq!(
        catalog
            .select(
                CognitivePath::Fast,
                CapabilityId(10),
                ModuleId(1),
                budget(200, 50)
            )
            .unwrap()
            .model,
        ModelId(4)
    );
    assert_eq!(
        catalog
            .select(
                CognitivePath::Fast,
                CapabilityId(10),
                ModuleId(1),
                budget(200, 9)
            )
            .unwrap()
            .model,
        ModelId(1)
    );
    assert_eq!(
        catalog
            .select(
                CognitivePath::Fast,
                CapabilityId(10),
                ModuleId(1),
                budget(60, 10)
            )
            .unwrap_err(),
        TarError::BudgetExceeded
    );
}

#[test]
fn select_distinguishes_not_found_unavailable_budget() {
    let mut catalog = ModelCatalog::<2>::new();
    assert_eq!(
        catalog
            .select(
                CognitivePath::Fast,
                CapabilityId(10),
                ModuleId(1),
                budget(1, 1)
            )
            .unwrap_err(),
        TarError::NotFound
    );
    catalog
        .register(specialist(1, 1, CognitivePath::Fast, 10, 100, 5, false))
        .unwrap();
    assert_eq!(
        catalog
            .select(
                CognitivePath::Fast,
                CapabilityId(10),
                ModuleId(1),
                budget(1000, 1000)
            )
            .unwrap_err(),
        TarError::Unavailable
    );
    catalog.set_available(ModelId(1), true).unwrap();
    assert_eq!(
        catalog
            .select(
                CognitivePath::Fast,
                CapabilityId(10),
                ModuleId(1),
                budget(10, 10)
            )
            .unwrap_err(),
        TarError::BudgetExceeded
    );
    assert_eq!(
        catalog
            .select(
                CognitivePath::Predictive,
                CapabilityId(10),
                ModuleId(1),
                budget(10, 10)
            )
            .unwrap_err(),
        TarError::NotFound
    );
    assert_eq!(
        catalog
            .select(
                CognitivePath::Fast,
                CapabilityId(10),
                ModuleId(2),
                budget(10, 10)
            )
            .unwrap_err(),
        TarError::NotFound
    );
}

#[test]
fn register_rejects_duplicate_and_overflow() {
    let mut catalog = ModelCatalog::<1>::new();
    catalog
        .register(specialist(1, 1, CognitivePath::Fast, 10, 1, 1, true))
        .unwrap();
    assert_eq!(
        catalog
            .register(specialist(1, 2, CognitivePath::Fast, 10, 1, 1, true))
            .unwrap_err(),
        TarError::InvalidInput
    );
    assert_eq!(
        catalog
            .register(specialist(2, 1, CognitivePath::Fast, 10, 1, 1, true))
            .unwrap_err(),
        TarError::CapacityExceeded
    );
    assert_eq!(
        catalog.set_available(ModelId(9), true).unwrap_err(),
        TarError::NotFound
    );
    let mut zero = ModelCatalog::<0>::new();
    assert_eq!(
        zero.register(specialist(1, 1, CognitivePath::Fast, 10, 1, 1, true))
            .unwrap_err(),
        TarError::CapacityExceeded
    );
    assert_eq!(
        zero.select(
            CognitivePath::Fast,
            CapabilityId(10),
            ModuleId(1),
            budget(1, 1)
        )
        .unwrap_err(),
        TarError::NotFound
    );
}
