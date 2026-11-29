import { PM_COMBOS } from "./run-pm.mjs";
import fs from "node:fs";
fs.writeFileSync((process.env.COV_W || "/tmp/check-coverage-scope-work") + "/pm-combos.json", JSON.stringify(PM_COMBOS));
