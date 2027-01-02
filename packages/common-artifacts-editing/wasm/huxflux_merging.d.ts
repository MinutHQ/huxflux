/* tslint:disable */
/* eslint-disable */

export class SharedDocument {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    /**
     * Starts with a file. `own` is for what is merged into it here.
     */
    static begin(kind: string, source: string, own: string): SharedDocument;
    /**
     * For somebody who has nothing yet.
     */
    everything(): Uint8Array;
    /**
     * After that, throw it away and open it again from what was saved.
     */
    isHarmed(): boolean;
    /**
     * Adds what is different between two versions of the file. Returns what everybody has to get.
     */
    merge(base: string, _new: string): Uint8Array;
    /**
     * As it was saved, with the changes since then. `own` must be another one than before.
     */
    static open(kind: string, saved: Uint8Array | number[], changes: Uint8Array[], own: string): SharedDocument;
    /**
     * Where the newest change since this version is, as a cursor for the other editors.
     */
    placeSince(version: Uint8Array | number[]): string | undefined;
    /**
     * Takes what an editor sent. Returns what everybody else has to get, which is empty if it was known already.
     */
    receive(json: string, editor: string): Uint8Array;
    /**
     * What somebody misses who has this version of it.
     */
    since(version: Uint8Array | number[]): Uint8Array;
    /**
     * Of the file, in bytes.
     */
    size(): number;
    /**
     * To save it. Nothing if it wouldn't open as the same document again. Then start a new one from the file.
     */
    toKeep(): Uint8Array | undefined;
    /**
     * What it includes.
     */
    version(): Uint8Array;
    /**
     * The content of the file.
     */
    written(): string;
}

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly __wbg_shareddocument_free: (a: number, b: number) => void;
    readonly shareddocument_begin: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly shareddocument_everything: (a: number) => [number, number, number, number];
    readonly shareddocument_isHarmed: (a: number) => number;
    readonly shareddocument_merge: (a: number, b: number, c: number, d: number, e: number) => [number, number, number, number];
    readonly shareddocument_open: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => [number, number, number];
    readonly shareddocument_placeSince: (a: number, b: number, c: number) => [number, number, number, number];
    readonly shareddocument_receive: (a: number, b: number, c: number, d: number, e: number) => [number, number, number, number];
    readonly shareddocument_since: (a: number, b: number, c: number) => [number, number, number, number];
    readonly shareddocument_size: (a: number) => number;
    readonly shareddocument_toKeep: (a: number) => [number, number, number, number];
    readonly shareddocument_version: (a: number) => [number, number];
    readonly shareddocument_written: (a: number) => [number, number, number, number];
    readonly __wbindgen_exn_store: (a: number) => void;
    readonly __externref_table_alloc: () => number;
    readonly __wbindgen_externrefs: WebAssembly.Table;
    readonly __wbindgen_malloc: (a: number, b: number) => number;
    readonly __wbindgen_realloc: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_free: (a: number, b: number, c: number) => void;
    readonly __externref_table_dealloc: (a: number) => void;
    readonly __externref_drop_slice: (a: number, b: number) => void;
    readonly __wbindgen_start: () => void;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput }} module - Passing `SyncInitInput` directly is deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init (module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>): Promise<InitOutput>;
