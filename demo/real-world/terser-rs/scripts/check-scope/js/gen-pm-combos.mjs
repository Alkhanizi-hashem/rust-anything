import { PM_COMBOS } from "./run-pm.mjs";
import fs from "node:fs";
fs.writeFileSync("/tmp/agents/scope/work/pm-combos.json", JSON.stringify(PM_COMBOS));
