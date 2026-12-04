#!/usr/bin/env node
"use strict";

const updated = process.argv[2] === "updated";
const now = Number(process.argv[3]) || Math.floor(Date.now() / 1000);
console.log(JSON.stringify({
  rate_limits: {
    five_hour: { used_percentage: updated ? 58 : 33, resets_at: now + 8220 },
    seven_day: { used_percentage: updated ? 53 : 51, resets_at: now + 442800 },
  },
}));
