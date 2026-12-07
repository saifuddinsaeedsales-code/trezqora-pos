import type { StatusDto } from "../lib/api";

export default function Blocked({ status }: { status: StatusDto }) {
  const text =
    status.boot === "HARDWARE_MISMATCH"
      ? "This computer does not match the installation. Use the recovery code and a license issued for this machine to move it."
      : status.error ?? "The system could not start.";
  return (
    <div className="mx-auto mt-24 max-w-xl rounded border border-red-300 bg-white p-6">
      <h1 className="mb-2 text-xl font-bold">TREZQORA cannot start</h1>
      <p className="mb-4">{text}</p>
      {status.machineId && <p className="text-sm">Machine ID: <b>{status.machineId}</b></p>}
    </div>
  );
}
