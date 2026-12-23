'use strict';

const fs = require('node:fs');
const path = require('node:path');
const [input, output] = process.argv.slice(2);
if (!input || !output || process.argv.length !== 4) {
  console.error('Usage: node generate.cjs INPUT OUTPUT');
  process.exit(2);
}
const text = fs.readFileSync(input, 'utf8').trimEnd();
const result = `${text} | platform=${process.platform} | arch=${process.arch}\n`;
fs.mkdirSync(path.dirname(path.resolve(output)), { recursive: true });
if (!fs.existsSync(output) || fs.readFileSync(output, 'utf8') !== result) {
  fs.writeFileSync(output, result, 'utf8');
}
console.log(result.trimEnd());
