/**
 * Normalize generated contract bytes before content hashing.
 *
 * Git may materialize text files with CRLF on Windows while CI uses LF. The
 * generated artifact identity is contractual content, not checkout encoding.
 */
export function normalizeArtifactBytes(value) {
  const input = Buffer.isBuffer(value) ? value : Buffer.from(value);
  return Buffer.from(input.toString("utf8").replace(/\r\n/g, "\n"), "utf8");
}

