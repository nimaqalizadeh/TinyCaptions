import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { TauriBackendBridge } from "./bridge/BackendBridge";
import "./styles.css";

const bridge = new TauriBackendBridge();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App bridge={bridge} />
  </StrictMode>
);
