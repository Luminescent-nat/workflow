import { Outlet } from "react-router-dom";
import AppNav from "@/components/Sidebar";

export default function App() {
  return (
    <div className="flex h-full flex-col bg-[var(--brand-50)] text-[var(--brand-800)]">
      <AppNav />
      <main className="flex min-w-0 flex-1 flex-col overflow-auto [&:has(.task-room-page)]:overflow-hidden">
        <Outlet />
      </main>
    </div>
  );
}
