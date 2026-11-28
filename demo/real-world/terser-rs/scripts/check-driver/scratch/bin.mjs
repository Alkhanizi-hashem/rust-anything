import "./trace.mjs";
import fs from "node:fs";
import path from "node:path";
import program from "commander";
import { _run_cli } from "./main.js";
const packageJson = { name: "terser", version: "5.51.4" };
program.name("terser");
_run_cli({ program, packageJson, fs, path }).catch((error) => { console.error(error); process.exitCode = 1; });
