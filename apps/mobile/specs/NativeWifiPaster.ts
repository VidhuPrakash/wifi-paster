import type { TurboModule } from 'react-native';
import { TurboModuleRegistry } from 'react-native';

export interface Spec extends TurboModule {
  start(): Promise<void>;
  stop(): Promise<void>;
  state(): Promise<string>;
  pair(code: string, ip: string): Promise<string>;
  scan(): Promise<string>;
  showCode(): Promise<string>;
  remove(name: string): Promise<void>;
  send(to: string): Promise<void>;
  sendClipboard(): Promise<void>;
  sendSharedText(): Promise<void>;
  dropShared(): Promise<void>;
  answer(id: number, accept: boolean): Promise<void>;
}

export default TurboModuleRegistry.getEnforcing<Spec>('WifiPaster');
