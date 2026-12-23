import React, { useCallback, useEffect, useState } from 'react';
import {
  Alert,
  PermissionsAndroid,
  Pressable,
  ScrollView,
  StatusBar,
  StyleSheet,
  Switch,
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
      style={[styles.button, quiet && styles.quiet]}
    >
      <Text style={[styles.buttonText, quiet && styles.quietText]}>
        {title}
      </Text>
    </Pressable>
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
      <StatusBar barStyle="dark-content" />
      <ScrollView
        contentContainerStyle={styles.body}
        keyboardShouldPersistTaps="handled"
      >
        <View style={styles.header}>
          <Text style={styles.title}>WifiPaster</Text>
          <Switch
            value={state.on}
            onValueChange={turn}
            accessibilityLabel="Sync on"
          />
        </View>

        {!!error && <Text style={styles.error}>{error}</Text>}
        {!!state.note && <Text style={styles.note}>{state.note}</Text>}

        {!state.on && (
          <Text style={styles.note}>Switch on to sync with your devices.</Text>
        )}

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
                <Text style={styles.note} numberOfLines={3}>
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
                  style={styles.device}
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
            </View>
            <Text style={styles.note}>
              {state.devices.length
                ? 'Tap a device to send files. Hold to remove it.'
                : 'No devices yet. Pair one.'}
            </Text>

            <Button
              title="Send my clipboard"
              onPress={() => run(Wifi.sendClipboard())}
            />
            <Button
              title={pairing ? 'Close pairing' : 'Pair a device'}
              quiet
              onPress={() => {
                setPairing(!pairing);
                setMine(null);
              }}
            />

            {pairing && (
              <View style={styles.card}>
                <Text style={styles.note}>
                  On a computer run `wifipaster pair`, then scan what it shows.
                </Text>
                <Button title="Scan QR" onPress={scan} />
                <TextInput
                  style={styles.input}
                  value={code}
                  onChangeText={setCode}
                  placeholder="Or type the code"
                  autoCapitalize="characters"
                  autoCorrect={false}
                />
                <TextInput
                  style={styles.input}
                  value={address}
                  onChangeText={setAddress}
                  placeholder="Address (only if not found)"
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

const INK = '#16202a';
const ACCENT = '#0b6e4f';

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: '#f6f7f5' },
  body: { padding: 20, gap: 14 },
  header: {
    flexDirection: 'row',
    justifyContent: 'space-between',
    alignItems: 'center',
  },
  title: { fontSize: 26, fontWeight: '700', color: INK },
  note: { fontSize: 14, color: '#55606b' },
  error: { fontSize: 14, color: '#a4232a' },
  strong: { fontSize: 16, fontWeight: '600', color: INK },
  card: { backgroundColor: '#fff', borderRadius: 14, padding: 16, gap: 10 },
  button: {
    backgroundColor: ACCENT,
    borderRadius: 12,
    padding: 14,
    alignItems: 'center',
  },
  buttonText: { color: '#fff', fontSize: 16, fontWeight: '600' },
  quiet: { backgroundColor: '#e3e8e5' },
  quietText: { color: INK },
  devices: { flexDirection: 'row', flexWrap: 'wrap', gap: 18 },
  device: { width: 88, alignItems: 'center', gap: 6 },
  circle: {
    width: 72,
    height: 72,
    borderRadius: 36,
    backgroundColor: ACCENT,
    alignItems: 'center',
    justifyContent: 'center',
  },
  initial: { color: '#fff', fontSize: 28, fontWeight: '700' },
  deviceName: { fontSize: 13, color: INK },
  bar: {
    height: 8,
    borderRadius: 4,
    backgroundColor: '#e3e8e5',
    overflow: 'hidden',
  },
  fill: { height: 8, backgroundColor: ACCENT },
  input: {
    borderWidth: 1,
    borderColor: '#c7cfca',
    borderRadius: 10,
    padding: 12,
    color: INK,
  },
  qr: { alignSelf: 'center', padding: 12, backgroundColor: '#fff' },
  qrRow: { flexDirection: 'row' },
  qrCell: { width: 6, height: 6 },
  qrDark: { backgroundColor: '#000' },
  code: { textAlign: 'center', fontFamily: 'monospace', color: INK },
});
