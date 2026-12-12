use anyhow::Result;
use artha_data::{Database, NSE_UDIFF_RESEARCH_PREFIX, SimulationClose};
use artha_domain::Bar;

fn bar(date: &str) -> Bar {
    Bar {
        instrument: "NSE:ALPHA".to_string(),
        date: date.to_string(),
        open_paise: 1000,
        high_paise: 1050,
        low_paise: 950,
        close_paise: 1020,
        volume: 10,
    }
}

#[test]
fn research_only_labels_cannot_be_overridden_by_duplicate_imports() -> Result<()> {
    let db = Database::memory()?;
    let current = bar("2025-01-03");
    assert_eq!(db.simulation_close("NSE:ALPHA")?, SimulationClose::Missing);
    db.import_bars(&[bar("2025-01-02")], "authorized history")?;
    let source = format!("{NSE_UDIFF_RESEARCH_PREFIX}synthetic fixture");
    db.import_bars(std::slice::from_ref(&current), &source)?;
    db.import_bars(std::slice::from_ref(&current), "another fixture")?;
    assert_eq!(db.simulation_close("NSE:ALPHA")?, SimulationClose::Withheld);
    assert!(db.simulation_history("NSE:ALPHA").is_err());
    assert_eq!(db.recent_bars("NSE:ALPHA", 1)?, [current]);
    Ok(())
}

#[test]
fn a_current_eligible_close_is_available_even_with_an_older_restricted_observation() -> Result<()> {
    let db = Database::memory()?;
    db.import_bars(&[bar("2025-01-02")], "nse-udiff-local:synthetic")?;
    let current = bar("2025-01-03");
    db.import_bars(std::slice::from_ref(&current), "authorized history")?;
    assert!(db.simulation_history("NSE:ALPHA").is_err());
    assert_eq!(
        db.simulation_close("NSE:ALPHA")?,
        SimulationClose::Price(current)
    );
    Ok(())
}
