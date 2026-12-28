// SPDX-License-Identifier: MIT
import { readFile, stat } from "node:fs/promises";
import { basename, dirname, join } from "node:path";
import { createHash } from "node:crypto";
import { steamManifest } from "./metadata";
import { noSymlinks, StateStore, type Install } from "./storage";
export function parseAcf(text: string): Record<string, any> | null {
  const lexer = /\s+|\/\/[^\n]*(?:\n|$)|"(?:\\.|[^"\\])*"|[{}]/gy,
    tokens: string[] = [];
  let offset = 0;
  while (offset < text.length) {
    lexer.lastIndex = offset;
    const match = lexer.exec(text);
    if (!match) return null;
    offset = lexer.lastIndex;
    if (!/^\s|^\/\//.test(match[0])) tokens.push(match[0]);
    if (tokens.length > 100000) return null;
  }
  let index = 0;
  const value = () => {
    const token = tokens[index++];
    if (!token?.startsWith('"')) throw Error();
    return JSON.parse(token) as string;
  };
  const object = (depth: number): Record<string, any> => {
    if (depth > 64 || tokens[index++] !== "{") throw Error();
    const result: Record<string, any> = Object.create(null);
    while (tokens[index] !== "}") {
      const key = value();
      if (Object.hasOwn(result, key)) throw Error();
      result[key] = tokens[index] === "{" ? object(depth + 1) : value();
    }
    index++;
    return result;
  };
  try {
    if (value() !== "AppState") return null;
    const result = object(0);
    return index === tokens.length ? result : null;
  } catch {
    return null;
  }
}
/**
 * The state in a manifest an earlier MyGS wrote for the game in `path` and nothing changed since.
 * The proof is its whole text: Steam writes more fields in another order, so a manifest that
 * Steam or another program wrote or touched never matches.
 */
export function mygsManifestState(
  content: string,
  id: string,
  path: string,
  shared = false,
) {
  const state = parseAcf(content);
  if (!state || state.appid !== id || state.installdir !== basename(path))
    return null;
  const installed = state.InstalledDepots ?? {};
  // parseAcf sorts numeric keys, so the order comes from the text.
  const depots = [...content.matchAll(/^\t\t"(\d+)"\n\t\t\{$/gm)].map(
    ([, depotId]) => ({
      appId: id,
      depotId: depotId!,
      manifestId: installed[depotId!]?.manifest,
      size: installed[depotId!]?.size,
    }),
  );
  try {
    const written = steamManifest(
      id,
      state.name,
      path,
      state.buildid,
      state.SizeOnDisk,
      state.LastOwner,
      depots,
      state.UserConfig?.language,
      state.UserConfig?.platform_override_source,
      shared,
    );
    return depots.length && written === content ? state : null;
  } catch {
    return null;
  }
}
export async function reconcileRegistration(
  store: StateStore,
  record: Install,
): Promise<Install> {
  if (record.pending || record.uninstalling || !record.manifestHash)
    return record;
  try {
    await noSymlinks(record.installDir);
    const path = join(
      dirname(dirname(record.installDir)),
      `appmanifest_${record.appId}.acf`,
    );
    await noSymlinks(path);
    if ((await stat(path)).size > 2 * 1024 * 1024)
      return { ...record, externalChange: true };
    const content = await readFile(path, "utf8"),
      hash = createHash("sha1").update(content).digest("hex");
    if (hash === record.manifestHash) return record;
    const acf = parseAcf(content),
      depots = acf?.InstalledDepots;
    if (
      !acf ||
      acf.appid !== record.appId ||
      acf.installdir !== basename(record.installDir) ||
      acf.buildid !== record.version ||
      acf.StateFlags !== "4" ||
      !depots ||
      Object.keys(depots).length !== record.depots.length ||
      record.depots.some((d) => depots[d.depotId]?.manifest !== d.manifestId)
    )
      return { ...record, externalChange: true };
    // Only non-content metadata changed, for example LastPlayed. Retain every
    // registered file/depot/build and update only the private observed ACF hash.
    const reconciled = { ...record, manifestHash: hash, externalChange: false };
    await store.saveInstall(reconciled);
    return reconciled;
  } catch {
    return { ...record, externalChange: true };
  }
}
