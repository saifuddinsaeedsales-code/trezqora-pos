import type { StatusDto } from "./api";

export type ShellBannerTone = "danger" | "notice";

/** EA-38: Capsule palette only (no amber): a failure is red, a reminder is Deep Navy with a Mint rule, as BackupBanner. */
export const SHELL_BANNER_CLASS: Record<ShellBannerTone, string> = {
  danger: "bg-danger text-white",
  notice: "border-b-2 border-primary bg-nav text-on-nav",
};

/** The shell's top banner: blocked posting (failure), a clock warning or an expiring licence (reminders). */
export function shellBanner(status: StatusDto | null): { tone: ShellBannerTone; text: string } | null {
  if (status && !status.postingAllowed) {
    return { tone: "danger", text: `Posting is blocked (license: ${status.licenseState}, clock: ${status.clockState}).` };
  }
  if (status?.clockState === "WARNING") return { tone: "notice", text: "System clock looks wrong. Fix it before it locks posting." };
  if (status?.licenseState === "EXPIRING_SOON") return { tone: "notice", text: `License expires in ${status.licenseDaysLeft} day(s).` };
  return null;
}
