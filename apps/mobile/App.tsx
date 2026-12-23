import React, { useCallback, useEffect, useState } from 'react';
import {
  Alert,
  PermissionsAndroid,
  Pressable,
  ScrollView,
  StatusBar,
  StyleSheet,
  Text,
  TextInput,
  View,
} from 'react-native';
import { SafeAreaProvider, SafeAreaView } from 'react-native-safe-area-context';
import { parsePairing } from './pairing';
import Wifi from './specs/NativeWifiPaster';

type State = {
  on: boolean;
  devices: string[];
  offer: {
    id: number;
    peer: string;
    files: number;
    bytes: number;
    first: string;
  } | null;
  percent: number | null;
  note: string;
  shared: string | null;
  sharedText: string | null;
};

const OFF: State = {
  on: false,
  devices: [],
  offer: null,
  percent: null,
  note: '',
  shared: null,
  sharedText: null,
};

function Button({
  title,
  onPress,
  quiet,
}: {
  title: string;
  onPress: () => void;
  quiet?: boolean;
}) {
  return (
    <Pressable
      accessibilityRole="button"
      onPress={onPress}
      style={({ pressed }) => [
        styles.button,
        quiet && styles.quiet,
        pressed && styles.pressed,
      ]}
    >
      <Text style={styles.buttonText}>{title}</Text>
    </Pressable>
  );
}

function Power({ on, onPress }: { on: boolean; onPress: () => void }) {
  return (
    <View style={styles.powerBox}>
      <Pressable
        accessibilityRole="switch"
        accessibilityState={{ checked: on }}
        accessibilityLabel="Sync"
        onPress={onPress}
        style={({ pressed }) => [
          styles.power,
          on && styles.powerOn,
          pressed && styles.pressed,
        ]}
      >
        <View style={[styles.ring, !on && styles.ringOff]} />
        <View style={[styles.stem, on && styles.stemOn]} />
      </Pressable>
      <Text style={styles.status}>{on ? 'Sync is on' : 'Sync is off'}</Text>
      <Text style={styles.note}>
        {on ? 'Tap to turn off' : 'Tap to sync with your devices'}
      </Text>
    </View>
  );
}

function Qr({ rows }: { rows: string[] }) {
  return (
    <View style={styles.qr} accessibilityLabel="Pairing QR code">
      {rows.map((row, y) => (
        <View key={y} style={styles.qrRow}>
          {row.split('').map((bit, x) => (
            <View
              key={x}
              style={[styles.qrCell, bit === '1' && styles.qrDark]}
            />
          ))}
        </View>
      ))}
    </View>
  );
}

function Screen() {
  const [state, setState] = useState<State>(OFF);
  const [error, setError] = useState('');
  const [pairing, setPairing] = useState(false);
  const [code, setCode] = useState('');
  const [address, setAddress] = useState('');
  const [mine, setMine] = useState<{ code: string; qr: string } | null>(null);

  const run = useCallback((work: Promise<unknown>) => {
    setError('');
    work.catch((e: Error) => setError(e.message));
  }, []);

  useEffect(() => {
    const read = () =>
      Wifi.state()
        .then(json => setState(JSON.parse(json)))
        .catch((e: Error) => setError(e.message));
    read();
    const timer = setInterval(read, 500);
    return () => clearInterval(timer);
  }, []);

  const turn = (on: boolean) => {
    if (!on) {
      return run(Wifi.stop());
    }
    run(
      // Storage is only asked on Android 9, to save received files.
      PermissionsAndroid.requestMultiple([
        'android.permission.POST_NOTIFICATIONS',
        'android.permission.WRITE_EXTERNAL_STORAGE',
      ]).then(() => Wifi.start()),
    );
  };

  const join = (input: string, ip: string) => {
    const parsed = parsePairing(input);
    if (!parsed) {
      return setError('That is not a WifiPaster code');
    }
    run(
      Wifi.pair(parsed.code, ip || parsed.ip).then(name => {
        setPairing(false);
        setCode('');
        setAddress('');
        Alert.alert('Paired', name);
      }),
    );
  };

  const scan = () =>
    run(
      Wifi.scan().then(found => {
        if (found) {
          join(found, '');
        }
      }),
    );

  const forget = (name: string) =>
    Alert.alert('Remove device?', name, [
      { text: 'Cancel', style: 'cancel' },
      {
        text: 'Remove',
        style: 'destructive',
        onPress: () => run(Wifi.remove(name)),
      },
    ]);

  const offer = state.offer;

  return (
    <SafeAreaView style={styles.screen}>
      <StatusBar barStyle="light-content" />
      <ScrollView
        contentContainerStyle={styles.body}
        keyboardShouldPersistTaps="handled"
      >
        <Text style={styles.title} accessibilityRole="header">
          WifiPaster
        </Text>

        {offer && (
          <View style={styles.card}>
            <Text style={styles.strong}>{offer.peer} wants to send</Text>
            <Text style={styles.note}>
              {offer.first}
              {offer.files > 1 ? ` and ${offer.files - 1} more` : ''} (
              {(offer.bytes / 1_000_000).toFixed(1)} MB)
            </Text>
            <Button
              title="Accept"
              onPress={() => run(Wifi.answer(offer.id, true))}
            />
            <Button
              title="Decline"
              quiet
              onPress={() => run(Wifi.answer(offer.id, false))}
            />
          </View>
        )}

        <Power on={state.on} onPress={() => turn(!state.on)} />

        {!!error && <Text style={styles.error}>{error}</Text>}
        {!!state.note && <Text style={styles.note}>{state.note}</Text>}

        {state.percent !== null && (
          <View
            style={styles.bar}
            accessibilityLabel={`${state.percent} percent`}
          >
            <View style={[styles.fill, { width: `${state.percent}%` }]} />
          </View>
        )}

        {state.on && (
          <>
            {state.sharedText && (
              <View style={styles.card}>
                <Text style={styles.strong}>
                  Send this text to your devices?
                </Text>
                <Text style={styles.cardText} numberOfLines={3}>
                  {state.sharedText}
                </Text>
                <Button
                  title="Send"
                  onPress={() => run(Wifi.sendSharedText())}
                />
                <Button
                  title="Cancel"
                  quiet
                  onPress={() => run(Wifi.dropShared())}
                />
              </View>
            )}

            {state.shared && (
              <View style={styles.card}>
                <Text style={styles.strong}>
                  Tap a device to send {state.shared}
                </Text>
                <Button
                  title="Cancel"
                  quiet
                  onPress={() => run(Wifi.dropShared())}
                />
              </View>
            )}

            <View style={styles.devices}>
              {state.devices.map(name => (
                <Pressable
                  key={name}
                  accessibilityRole="button"
                  accessibilityLabel={`Send files to ${name}`}
                  accessibilityHint="Hold to remove"
                  style={({ pressed }) => [
                    styles.device,
                    pressed && styles.pressed,
                  ]}
                  onPress={() => run(Wifi.send(name))}
                  onLongPress={() => forget(name)}
                >
                  <View style={styles.circle}>
                    <Text style={styles.initial}>
                      {name.slice(0, 1).toUpperCase()}
                    </Text>
                  </View>
                  <Text style={styles.deviceName} numberOfLines={1}>
                    {name}
                  </Text>
                </Pressable>
              ))}
              <Pressable
                accessibilityRole="button"
                accessibilityState={{ expanded: pairing }}
                style={({ pressed }) => [
                  styles.device,
                  pressed && styles.pressed,
                ]}
                onPress={() => {
                  setPairing(!pairing);
                  setMine(null);
                }}
              >
                <View style={[styles.circle, styles.add]}>
                  <Text style={styles.initial}>{pairing ? '×' : '+'}</Text>
                </View>
                <Text style={styles.deviceName}>
                  {pairing ? 'Close' : 'Pair'}
                </Text>
              </Pressable>
            </View>
            <Text style={styles.note}>
              {state.devices.length
                ? 'Tap a device to send files. Hold to remove it.'
                : 'No devices yet. Tap Pair to add your computer.'}
            </Text>

            {pairing && (
              <View style={styles.card}>
                <Text style={styles.cardText}>
                  1. On your computer run: wifipaster pair{'\n'}
                  2. Scan the code it shows.
                </Text>
                <Button title="Scan QR" onPress={scan} />
                <TextInput
                  style={styles.input}
                  value={code}
                  onChangeText={setCode}
                  placeholder="Or type the code"
                  placeholderTextColor={MUTED}
                  autoCapitalize="characters"
                  autoCorrect={false}
                />
                <TextInput
                  style={styles.input}
                  value={address}
                  onChangeText={setAddress}
                  placeholder="Address (only if not found)"
                  placeholderTextColor={MUTED}
                  keyboardType="numbers-and-punctuation"
                />
                <Button
                  title="Join"
                  onPress={() => join(code, address.trim())}
                />
                <Button
                  title="Show my code to another phone"
                  quiet
                  onPress={() =>
                    run(Wifi.showCode().then(json => setMine(JSON.parse(json))))
                  }
                />
                {mine && (
                  <>
                    <Qr rows={mine.qr.split('\n')} />
                    <Text selectable style={styles.code}>
                      {mine.code}
                    </Text>
                  </>
                )}
              </View>
            )}

            <Button
              title="Send my clipboard"
              onPress={() => run(Wifi.sendClipboard())}
            />
          </>
        )}
      </ScrollView>
    </SafeAreaView>
  );
}

export default function App() {
  return (
    <SafeAreaProvider>
      <Screen />
    </SafeAreaProvider>
  );
}

const BG = '#101418';
const SURFACE = '#1f2933';
const INK = '#eef2f5';
const MUTED = '#a9b6c4';
// Dark enough for white button text (5.2:1).
const ACCENT = '#2563eb';

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: BG },
  body: { padding: 20, gap: 14, flexGrow: 1 },
  title: {
    fontSize: 22,
    fontWeight: '700',
    color: INK,
    textAlign: 'center',
  },
  note: { fontSize: 14, color: MUTED, textAlign: 'center' },
  error: { fontSize: 14, color: '#ff9a9f', textAlign: 'center' },
  strong: { fontSize: 16, fontWeight: '600', color: INK },
  cardText: { fontSize: 14, lineHeight: 22, color: MUTED },
  card: { backgroundColor: SURFACE, borderRadius: 16, padding: 16, gap: 10 },
  pressed: { opacity: 0.7 },
  powerBox: { alignItems: 'center', gap: 4, marginVertical: 16 },
  power: {
    width: 144,
    height: 144,
    borderRadius: 72,
    backgroundColor: SURFACE,
    alignItems: 'center',
    justifyContent: 'center',
    marginBottom: 14,
  },
  powerOn: { backgroundColor: ACCENT, elevation: 10, shadowColor: ACCENT },
  ring: {
    width: 56,
    height: 56,
    borderRadius: 28,
    borderWidth: 6,
    borderColor: INK,
  },
  ringOff: { borderColor: MUTED },
  // Breaks the ring at the top to make the power sign.
  stem: {
    position: 'absolute',
    top: 36,
    width: 18,
    height: 36,
    borderLeftWidth: 6,
    borderRightWidth: 6,
    borderColor: SURFACE,
    backgroundColor: MUTED,
  },
  stemOn: { borderColor: ACCENT, backgroundColor: INK },
  status: { fontSize: 18, fontWeight: '700', color: INK },
  button: {
    backgroundColor: ACCENT,
    borderRadius: 14,
    padding: 15,
    alignItems: 'center',
  },
  buttonText: { color: '#fff', fontSize: 16, fontWeight: '600' },
  quiet: { backgroundColor: '#34414e' },
  devices: {
    flexDirection: 'row',
    flexWrap: 'wrap',
    justifyContent: 'center',
    gap: 18,
  },
  device: { width: 80, alignItems: 'center', gap: 6 },
  circle: {
    width: 64,
    height: 64,
    borderRadius: 32,
    backgroundColor: SURFACE,
    alignItems: 'center',
    justifyContent: 'center',
  },
  add: {
    backgroundColor: 'transparent',
    borderWidth: 2,
    borderStyle: 'dashed',
    borderColor: '#66778a',
  },
  initial: { color: INK, fontSize: 26, fontWeight: '700' },
  deviceName: { fontSize: 13, color: INK },
  bar: {
    height: 8,
    borderRadius: 4,
    backgroundColor: SURFACE,
    overflow: 'hidden',
  },
  fill: { height: 8, backgroundColor: '#60a5fa' },
  input: {
    borderWidth: 1,
    borderColor: '#66778a',
    borderRadius: 12,
    padding: 12,
    color: INK,
  },
  qr: { alignSelf: 'center', padding: 12, backgroundColor: '#fff' },
  qrRow: { flexDirection: 'row' },
  qrCell: { width: 6, height: 6 },
  qrDark: { backgroundColor: '#000' },
  code: { textAlign: 'center', fontFamily: 'monospace', color: INK },
});
