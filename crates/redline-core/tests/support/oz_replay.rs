#[test]
#[ignore = "Run sh proofs/openzeppelin/check.sh to build the upstream WASM"]
fn upstream_enumeration() {
    let cfg = default_config();
    let mut mem = MemorySnapshotSource::new();
    let a = make_account(1);
    let b = make_account(2);
    insert_account(&mut mem, &a);
    insert_account(&mut mem, &b);
    let wasm = std::fs::read(std::env::var("ENUM_WASM").unwrap()).unwrap();
    let c = install_contract(&mut mem, [0x81; 32], wasm);
    let snap: Rc<dyn SnapshotSource> = Rc::new(mem);
    for role in ["WLISTED", "AUDITOR"] {
        let hf_a = call_fn(&c, "enumerate", role_args("WLISTED", &a));
        let hf_b = call_fn(&c, "enumerate", role_args(role, &b));
        let check = run_concurrency_check_with_options(
            &cfg,
            default_ledger_info(&cfg),
            snap.clone(),
            &hf_a,
            &a,
            &hf_b,
            &b,
            true,
            None,
        );
        println!("RESULT {role} {}", serde_json::to_string(&check).unwrap());
        assert_eq!(check.order_traces.len(), 2);
        for t in check.order_traces {
            assert_eq!(t.tx_b_enforcing_on_s0, "SUCCESS");
            assert!(t
                .shared_write_keys
                .iter()
                .any(|k| k.contains("ExistingRoles")));
            if role == "WLISTED" {
                assert_eq!(t.verdict, "FOOTPRINT_INVALIDATION_RACE");
                assert_eq!(t.tx_b_on_s1, "TRAPPED");
                assert!(t
                    .newly_required_keys
                    .iter()
                    .any(|k| k.contains("RoleAccounts")
                        && k.contains("WLISTED")
                        && k.contains(r#""index": 1,"#)));
                assert_eq!(t.recovery.unwrap().status, "SUCCESS");
            } else {
                assert_eq!(t.tx_b_on_s1, "SUCCESS");
                assert!(t.newly_required_keys.is_empty());
                assert_eq!(t.verdict, "WRITE_HOTSPOT_CONTENTION");
            }
        }
    }
}
