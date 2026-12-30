// Set by Vite using the same build-time receiver pin as the Rust host.
declare const __WINDECK_MIRROR__: boolean;
export const hasMirrorReceiver = typeof __WINDECK_MIRROR__ !== 'undefined' && __WINDECK_MIRROR__;
