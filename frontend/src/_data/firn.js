import { readFileSync } from "node:fs";

const { version, homepage, repository } = JSON.parse(readFileSync("package.json", "utf8"));

export default { version, homepage, repository };
