import { parsePairing } from '../pairing';

const code = 'ABCDEFGHIJKLMNOPQRSTUVWXY2';

test('reads the QR shown by a computer', () => {
  expect(parsePairing(`wifipaster:${code}@192.168.1.20:47823`)).toEqual({
    code,
    ip: '192.168.1.20:47823',
  });
});

test('accepts a typed code, with spaces and small letters', () => {
  expect(parsePairing(`  ${code.toLowerCase()} `)).toEqual({ code, ip: '' });
});

test('rejects anything else', () => {
  expect(parsePairing('https://example.com')).toBeNull();
  expect(parsePairing('')).toBeNull();
});

test('a QR without a usable address still gives the code', () => {
  expect(parsePairing(`wifipaster:${code}@THIS-IP:47823`)).toEqual({
    code,
    ip: '',
  });
});
