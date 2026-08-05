import clsx from "clsx";

export type Msg = { ok: boolean; text: string } | null;

export default function Banner({ msg }: { msg: Msg }) {
  if (!msg) return null;
  return (
    <div
      className={clsx(
        "mb-4 rounded-xl border px-4 py-2.5 text-xs animate-fade-in",
        msg.ok ? "border-emerald-200 bg-emerald-50 text-emerald-700" : "border-red-200 bg-red-50 text-red-700",
      )}
    >
      {msg.text}
    </div>
  );
}
