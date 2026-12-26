import { type StatusDto } from "../lib/api";
import { Rehost, RestoreFromBackup, UnlockKey } from "./Recovery";

export default function Blocked({ status }: { status: StatusDto }) {
  const text =
    status.boot === "HARDWARE_MISMATCH"
      ? "This computer does not match the installation. Use the recovery code and a license issued for this machine to move it."
      : status.boot === "KEY_LOCKED"
        ? "This Windows user cannot open the shop's data key, for example after Windows was reinstalled. Your data is safe on this computer."
        : status.error ?? "The system could not start.";
  return (
    <div className="mx-auto mt-24 max-w-xl tz-section border-danger">
      <h1 className="mb-2 text-xl font-bold">TREZQORA cannot start</h1>
      <p className="mb-4">{text}</p>
      {status.machineId && <p className="text-sm">Machine ID: <b>{status.machineId}</b></p>}
      {status.boot === "HARDWARE_MISMATCH" && <div className="mt-6 border-t border-border pt-4 text-sm"><Rehost /></div>}
      {status.boot === "KEY_LOCKED" && <div className="mt-6 border-t border-border pt-4 text-sm"><UnlockKey /></div>}
      <div className="mt-6 border-t border-border pt-4 text-sm"><RestoreFromBackup /></div>
    </div>
  );
}
