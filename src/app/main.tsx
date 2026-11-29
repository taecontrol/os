import { QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider } from "@tanstack/react-router";
import "@ui-sdk/core/web.css";
import { createRoot } from "react-dom/client";
import { makeQueryClient, readAgainOnReturn } from "./queries.ts";
import { makeRouter } from "./router.tsx";
import "./styles.css";
import "./timing.ts";

const queryClient = makeQueryClient();
const router = makeRouter(queryClient);
readAgainOnReturn(queryClient);

const root = document.getElementById("root");
if (root === null) throw new Error("index.html has no #root element");

createRoot(root).render(
  <QueryClientProvider client={queryClient}>
    <RouterProvider router={router} />
  </QueryClientProvider>,
);
