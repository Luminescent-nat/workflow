import { createHashRouter } from "react-router-dom";
import App from "@/App";
import Delivery from "@/pages/Delivery";
import Studio from "@/pages/Studio";
import TaskRoom from "@/pages/TaskRoom";
import Environment from "@/pages/Environment";
import Providers from "@/pages/Providers";
import Workspaces from "@/pages/Workspaces";
import Sessions from "@/pages/Sessions";
import Settings from "@/pages/Settings";

export const router = createHashRouter([
  {
    path: "/",
    element: <App />,
    children: [
      { index: true, element: <TaskRoom /> },
      { path: "team-settings", element: <Studio /> },
      { path: "studio", element: <Studio /> },
      { path: "deliveries", element: <Delivery /> },
      { path: "environment", element: <Environment /> },
      { path: "providers", element: <Providers /> },
      { path: "workspaces", element: <Workspaces /> },
      { path: "sessions", element: <Sessions /> },
      { path: "settings", element: <Settings /> },
    ],
  },
]);
