use artha_research::{EventKind, calendar_filtered};

#[test]
fn watchlist_scope_is_applied_after_revisions_and_before_return() {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        file.path(),
        "event_id,announced_on,event_date,status,kind,instrument,title,source\n\
        earn,2025-08-01,2025-08-25,scheduled,earnings,NSE:ALPHA,Results,Synthetic\n\
        moved,2025-08-01,2025-08-24,scheduled,dividend,NSE:ALPHA,Record date,Synthetic\n\
        moved,2025-08-12,2025-10-10,scheduled,dividend,NSE:ALPHA,New record date,Synthetic\n\
        split,2025-08-02,2025-08-28,scheduled,split,BSE:900001,Split date,Synthetic\n\
        market,2025-08-04,2025-08-29,scheduled,macro,,Release,Synthetic\n",
    )
    .unwrap();
    let ids = vec!["nse:alpha".into()];
    let projected = |kinds: &[EventKind]| {
        calendar_filtered(file.path(), "2025-08-15", "2025-09-01", Some(&ids), kinds).unwrap()
    };
    let events = projected(&[]);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_id, "earn");
    assert!(projected(&[EventKind::Dividend]).is_empty());
    assert_eq!(projected(&[EventKind::Earnings]).len(), 1);
    assert!(
        calendar_filtered(file.path(), "2025-08-15", "2025-09-01", Some(&[]), &[])
            .unwrap()
            .is_empty()
    );
}
