export type Protocol = 'google-cast' | 'dlna' | 'air-play' | 'miracast' | 'webrtc';
export type Mode = 'media' | 'web' | 'mirror';
export type Support = 'supported' | 'experimental' | 'unknown' | 'unsupported';
export type PlaybackState = 'idle' | 'loading' | 'playing' | 'paused'
  | 'failed' | 'source-changed' | 'unknown';
export type StopOutcome = 'stopped' | 'already-idle' | 'source-changed';

export type CastErrorCode = 'DiscoveryDenied' | 'NetworkUnreachable' | 'Timeout'
  | 'UnsupportedMode' | 'InvalidEndpoint' | 'InvalidSource' | 'SessionConflict'
  | 'ReceiverRejected' | 'Internal';

export interface CastError {
  code: CastErrorCode;
  message: string;
}

export interface Capability {
  mode: Mode;
  support: Support;
  audio: boolean | null;
}

export interface Endpoint {
  protocol: Protocol;
  id: string;
  address: string;
  description_url?: string;
  capabilities: Capability[];
}

export interface Device {
  id: string;
  name: string;
  endpoints: Endpoint[];
}

export interface DiscoverySnapshot {
  devices: Device[];
  errors: { protocol: Protocol; error: CastError }[];
}

export interface CastingOption {
  endpoint: Endpoint;
  mode: Mode;
  support: Support;
}

export interface MediaSource {
  url: string;
  mimeType: string;
}

export interface Session {
  readonly endpointId: string;
  readonly protocol: Protocol;
  status(): Promise<PlaybackState>;
  stop(): Promise<StopOutcome>;
}

export interface DiscoveryWatch {
  next(timeoutMs?: number): Promise<DiscoverySnapshot | null>;
  stop(): Promise<void>;
}

export function discover(options?: { timeoutMs?: number }): Promise<DiscoverySnapshot>;
export function options(device: Device, mode?: Mode): CastingOption[];
export function probeMedia(endpoint: Endpoint): Promise<void>;
export function play(endpoint: Endpoint, source: MediaSource): Promise<Session>;
export function watch(options?: { scanTimeoutMs?: number; intervalMs?: number }): DiscoveryWatch;
