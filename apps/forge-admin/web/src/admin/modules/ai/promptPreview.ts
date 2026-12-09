/** Client-side prompt template preview — fail closed on missing required vars. */

export type PromptVariableDraft = {
  name: string;
  required: boolean;
  default?: string | null;
};

const VAR_RE = /\{\{\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\}\}/g;

export function extractTemplateVariables(content: string): string[] {
  const found = new Set<string>();
  for (const match of content.matchAll(VAR_RE)) {
    found.add(match[1]);
  }
  return [...found];
}

export function missingRequiredVariables(
  messages: Array<{ content: string }>,
  variables: PromptVariableDraft[],
  values: Record<string, string>,
): string[] {
  const used = new Set<string>();
  for (const msg of messages) {
    for (const name of extractTemplateVariables(msg.content)) {
      used.add(name);
    }
  }
  const missing: string[] = [];
  for (const name of used) {
    const def = variables.find((v) => v.name === name);
    const required = def?.required ?? true;
    const hasDefault = Boolean(def?.default);
    const provided = Object.prototype.hasOwnProperty.call(values, name) && values[name] !== "";
    if (required && !provided && !hasDefault) {
      missing.push(name);
    }
  }
  for (const def of variables) {
    if (!def.required) continue;
    const provided =
      Object.prototype.hasOwnProperty.call(values, def.name) && values[def.name] !== "";
    if (!provided && !def.default && used.has(def.name)) {
      if (!missing.includes(def.name)) missing.push(def.name);
    }
  }
  return missing;
}

export function renderPromptPreview(
  content: string,
  values: Record<string, string>,
  defaults: Record<string, string> = {},
): string {
  return content.replace(VAR_RE, (_full, name: string) => {
    if (Object.prototype.hasOwnProperty.call(values, name) && values[name] !== "") {
      return values[name];
    }
    if (Object.prototype.hasOwnProperty.call(defaults, name)) {
      return defaults[name];
    }
    return `{{${name}}}`;
  });
}
