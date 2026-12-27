// Only for the WLISTED proof contract. The first index can move between runs.
export function verifiedRecovery(trace, contract) {
  const slots = trace.recovery?.indexed_slots;
  if (trace.recovery?.status !== "SUCCESS" || slots?.length !== 2) return false;
  const [initial, next] = slots;
  const prefix = "ContractData(Persistent, " + contract + ', ["Role';
  const slot = (i) => prefix + 'Account", "WLISTED", ' + i + "])";
  return (
    Number.isSafeInteger(initial) &&
    initial >= 0 &&
    next === initial + 1 &&
    next < 4294967295 &&
    trace.shared_write_keys?.length === 2 &&
    trace.shared_write_keys.includes(prefix + 'Count", "WLISTED"])') &&
    trace.shared_write_keys.includes(slot(initial)) &&
    trace.newly_required_keys?.length === 1 &&
    trace.newly_required_keys[0] === "RW: " + slot(next)
  );
}
