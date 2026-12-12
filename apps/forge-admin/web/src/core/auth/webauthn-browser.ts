import type { WebAuthnAssertFinish, WebAuthnAssertOptions } from "@/core/platform/types";

function b64urlToBytes(value: string): Uint8Array<ArrayBuffer> {
  const padded = value.replace(/-/g, "+").replace(/_/g, "/");
  const pad = padded.length % 4 === 0 ? "" : "=".repeat(4 - (padded.length % 4));
  const binary = atob(padded + pad);
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) out[i] = binary.charCodeAt(i);
  return out;
}

function bytesToB64url(bytes: ArrayBuffer | Uint8Array): string {
  const view = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
  let binary = "";
  for (let i = 0; i < view.length; i += 1) binary += String.fromCharCode(view[i]);
  return btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/g, "");
}

function credentialIdBytes(id: string): Uint8Array<ArrayBuffer> {
  try {
    return b64urlToBytes(id);
  } catch {
    return new TextEncoder().encode(id) as Uint8Array<ArrayBuffer>;
  }
}

function credentialIdString(rawId: ArrayBuffer): string {
  const bytes = new Uint8Array(rawId);
  try {
    const asText = new TextDecoder().decode(bytes);
    if (/^[\x20-\x7e]+$/.test(asText)) return asText;
  } catch {
    /* fall through */
  }
  return bytesToB64url(bytes);
}

function signCountFromAuthenticatorData(authData: ArrayBuffer): number {
  const view = new DataView(authData);
  if (view.byteLength < 37) return 0;
  return view.getUint32(33, false);
}

export function webAuthnApiAvailable(): boolean {
  return (
    typeof window !== "undefined" &&
    typeof window.PublicKeyCredential !== "undefined" &&
    typeof navigator.credentials?.get === "function"
  );
}

/**
 * Run `navigator.credentials.get` for an assert/begin payload and map to finish body.
 */
export async function collectWebAuthnAssertion(
  pendingToken: string,
  options: WebAuthnAssertOptions,
): Promise<WebAuthnAssertFinish> {
  if (!webAuthnApiAvailable()) {
    throw new Error("WebAuthn API unavailable");
  }

  const credential = (await navigator.credentials.get({
    publicKey: {
      challenge: b64urlToBytes(options.challenge_b64),
      rpId: options.rp_id,
      allowCredentials: options.allow_credential_ids.map((id) => ({
        type: "public-key" as const,
        id: credentialIdBytes(id),
      })),
      userVerification: "preferred",
      timeout: 60_000,
    },
  })) as PublicKeyCredential | null;

  if (!credential || !(credential.response instanceof AuthenticatorAssertionResponse)) {
    throw new Error("WebAuthn assertion cancelled");
  }

  const response = credential.response;
  return {
    pending_token: pendingToken,
    challenge_id: options.challenge_id,
    challenge_b64: options.challenge_b64,
    credential_id: credentialIdString(credential.rawId),
    sign_count: signCountFromAuthenticatorData(response.authenticatorData),
    client_data_json_b64: bytesToB64url(response.clientDataJSON),
    authenticator_data_b64: bytesToB64url(response.authenticatorData),
    signature_b64: bytesToB64url(response.signature),
    client_origin: options.origin || window.location.origin,
  };
}
