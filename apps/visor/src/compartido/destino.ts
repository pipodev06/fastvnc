/** "host:puerto", con corchetes si el host es IPv6 ("[fe80::1]:5950"). */
export function textoDestino(host: string, puerto: number): string {
  return host.includes(":") ? `[${host}]:${puerto}` : `${host}:${puerto}`;
}
