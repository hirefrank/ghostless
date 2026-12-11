import "./styles/tokens.css";
import "./styles/layout.css";
import { mountApp } from "./app.ts";

const root = document.getElementById("app");
if (!root) {
  throw new Error("Missing #app mount root");
}

const app = mountApp(root);
void app.bootstrapFromLaunch();
