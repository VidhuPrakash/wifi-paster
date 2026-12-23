/** `wifipaster:CODE@IP:PORT` from a QR, or just the code typed by hand. */
export function parsePairing(
  input: string,
): { code: string; ip: string } | null {
  const match = input
    .trim()
    .match(/^(?:wifipaster:)?([A-Z2-7]{26})(?:@(\S*))?$/i);
  if (!match) {
    return null;
  }
  const ip = /^\d{1,3}(\.\d{1,3}){3}:\d+$/.test(match[2] ?? '') ? match[2] : '';
  return { code: match[1].toUpperCase(), ip };
}
