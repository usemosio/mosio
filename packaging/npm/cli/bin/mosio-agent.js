#!/usr/bin/env node
// `mosio-agent` from the platform package, with the same MOSIO_HOME / kit environment as `mosio`.
import { runAgent } from "../lib/launcher.mjs";

runAgent(process.argv.slice(2));
