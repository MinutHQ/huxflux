/* tslint:disable */
/* eslint-disable */

export class Answer {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    /**
     * Names and values in turn.
     */
    headers(): string[];
    /**
     * The next part of the content, or nothing at its end.
     */
    next(): Promise<Uint8Array | undefined>;
    readonly status: number;
}

export class Connection {
    free(): void;
    [Symbol.dispose](): void;
    end(): void;
    finish(): void;
    /**
     * Waits until the next request can be sent. False if that will never be.
     */
    isUsable(): Promise<boolean>;
    /**
     * `send` gets the bytes for the WebSocket. `close` is called when the connection has ended.
     */
    constructor(send: Function, close: Function);
    /**
     * Fails unless the other side is the hub with the key `hub`.
     */
    open(_private: Uint8Array | number[], hub: string): Promise<void>;
    /**
     * Waits until it is on its way. False if the hub doesn't want any more of it.
     */
    push(part: Uint8Array | number[]): Promise<boolean>;
    receive(bytes: Uint8Array | number[]): void;
    /**
     * `headers` has names and values in turn. If `has_content`, follow with `push` and `finish`.
     *
     * Not `async`, because then `push` could come before the start of the request.
     */
    request(method: string, path: string, headers: string[], has_content: boolean): Promise<Answer>;
}

export class PairingLink {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    code: string;
    hub: string;
    key: string;
    relay: string;
}

/**
 * A new private key.
 */
export function newKey(): Uint8Array;

export function readLink(text: string): PairingLink;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly __wbg_answer_free: (a: number, b: number) => void;
    readonly __wbg_connection_free: (a: number, b: number) => void;
    readonly __wbg_get_answer_status: (a: number) => number;
    readonly __wbg_get_pairinglink_code: (a: number) => [number, number];
    readonly __wbg_get_pairinglink_hub: (a: number) => [number, number];
    readonly __wbg_get_pairinglink_key: (a: number) => [number, number];
    readonly __wbg_get_pairinglink_relay: (a: number) => [number, number];
    readonly __wbg_pairinglink_free: (a: number, b: number) => void;
    readonly __wbg_set_pairinglink_code: (a: number, b: number, c: number) => void;
    readonly __wbg_set_pairinglink_hub: (a: number, b: number, c: number) => void;
    readonly __wbg_set_pairinglink_key: (a: number, b: number, c: number) => void;
    readonly __wbg_set_pairinglink_relay: (a: number, b: number, c: number) => void;
    readonly answer_headers: (a: number) => [number, number];
    readonly answer_next: (a: number) => any;
    readonly connection_end: (a: number) => void;
    readonly connection_finish: (a: number) => void;
    readonly connection_isUsable: (a: number) => any;
    readonly connection_new: (a: any, b: any) => number;
    readonly connection_open: (a: number, b: number, c: number, d: number, e: number) => any;
    readonly connection_push: (a: number, b: number, c: number) => any;
    readonly connection_receive: (a: number, b: number, c: number) => void;
    readonly connection_request: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => [number, number, number];
    readonly newKey: () => [number, number, number, number];
    readonly readLink: (a: number, b: number) => [number, number, number];
    readonly ring_core_0_17_14__bn_mul_mont: (a: number, b: number, c: number, d: number, e: number, f: number) => void;
    readonly wasm_bindgen_26c279e738c38cdc___convert__closures_____invoke___js_sys_1c2476551a5f8959___Function_fn_wasm_bindgen_26c279e738c38cdc___JsValue_____wasm_bindgen_26c279e738c38cdc___sys__Undefined___js_sys_1c2476551a5f8959___Function_fn_wasm_bindgen_26c279e738c38cdc___JsValue_____wasm_bindgen_26c279e738c38cdc___sys__Undefined_______true_: (a: number, b: number, c: any, d: any) => void;
    readonly wasm_bindgen_26c279e738c38cdc___convert__closures_____invoke___wasm_bindgen_26c279e738c38cdc___JsValue__core_6a51abefd5362b2___result__Result_____wasm_bindgen_26c279e738c38cdc___JsError___true_: (a: number, b: number, c: any) => [number, number];
    readonly __wbindgen_malloc: (a: number, b: number) => number;
    readonly __wbindgen_realloc: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_free: (a: number, b: number, c: number) => void;
    readonly __wbindgen_exn_store: (a: number) => void;
    readonly __externref_table_alloc: () => number;
    readonly __wbindgen_externrefs: WebAssembly.Table;
    readonly __wbindgen_destroy_closure: (a: number, b: number) => void;
    readonly __externref_drop_slice: (a: number, b: number) => void;
    readonly __externref_table_dealloc: (a: number) => void;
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
