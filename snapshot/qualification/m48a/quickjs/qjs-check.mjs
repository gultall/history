#!/bin/qjs
import * as std from "std";
import { answer } from "./qjs-module.js";

if (!import.meta.main || scriptArgs[1] !== "two words" || std.getenv("M48A_JS") !== "visible")
    throw Error("missing module metadata, arguments or environment");
const path = "qjs-data.json";
const output = std.open(path, "w");
if (!output) throw Error("cannot create file");
output.puts(JSON.stringify({ number: await answer() }));
if (output.error() || output.close() < 0) throw Error("cannot write file");
print(JSON.parse(std.loadFile(path)).number);
