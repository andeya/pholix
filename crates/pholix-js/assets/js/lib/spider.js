import * as entry from %s;
import host from 'catvod:host';
import {Spider} from 'catvod';
import {stringify} from 'assets://js/lib/net.js';
import {dialogActions} from 'assets://js/lib/dialog.js';

const instance = spiderInstance(entry.default);
if (!instance) throw new TypeError('Spider requires a default class extending Spider, or a drpy rule object');
host.attach(createSpider(instance), dialogActions);

/// 插件导出可以是 `Spider` 子类，也可以是 drpy2 的规则对象（社区用量最大的一类）。
function spiderInstance(candidate) {
    if (typeof candidate === 'function' && candidate.prototype instanceof Spider) return new candidate();
    if (typeof candidate === 'object' && candidate !== null) return drpyApi(candidate);
    return null;
}

/// drpy2 的方法名与 CatVod 不同，逐项映射；缺省方法给出空结果，避免调用时才崩。
function drpyApi(rule) {
    if (typeof rule.home !== 'function' && typeof rule.homeVod !== 'function') return null;
    return {
        homeContent: () => (typeof rule.home === 'function' ? rule.home() : {list: []}),
        homeVideoContent: () => (typeof rule.homeVod === 'function' ? rule.homeVod() : {list: []}),
        categoryContent: (tid, pg, filter, extend) => rule.category(tid, pg, filter, extend),
        detailContent: (ids) => rule.detail(Array.isArray(ids) ? ids[0] : ids),
        searchContent: (key, quick, pg) => rule.search(key, quick, pg),
        playerContent: (flag, id) => rule.play(flag, id),
        liveContent: () => '',
        action: () => '',
        init: (extend) => (typeof rule.init === 'function' ? rule.init(extend) : undefined),
        proxy: (params) => rule.proxy(params),
        manualVideoCheck: () => false,
        isVideoFormat: () => false,
        destroy: () => (typeof rule.destroy === 'function' ? rule.destroy() : undefined),
    };
}

function createSpider(api) {
    const wrapped = Object.create(api);
    for (const name of ['homeContent', 'homeVideoContent', 'categoryContent', 'detailContent', 'searchContent', 'playerContent', 'liveContent', 'action']) bindSpiderMethod(wrapped, api, name, true);
    for (const name of ['init', 'proxy', 'manualVideoCheck', 'isVideoFormat']) bindSpiderMethod(wrapped, api, name, false);
    bindDanmaku(wrapped, api);
    return wrapped;
}

function output(value, method) {
    if (method === 'liveContent' && typeof value === 'string') return value;
    // drpy2 的规则对象直接返回 JSON 文本（`homeParse` 的 `JSON.stringify`），照收。
    if (typeof value === 'string') {
        const trimmed = value.trim();
        if (trimmed[0] === '{' || trimmed[0] === '[') return trimmed;
    }
    if (!value || typeof value !== 'object') throw new TypeError('Spider data must be an object or array');
    const json = stringify(value);
    if (json[0] !== '{' && json[0] !== '[') throw new TypeError('Spider data must be an object or array');
    return json;
}

function bindSpiderMethod(wrapped, api, name, serialize) {
    Object.defineProperty(wrapped, name, {
        value: async function(...args) {
            const value = await api[name](...args);
            return serialize ? output(value, name) : value;
        },
        writable: true, configurable: true, enumerable: true
    });
}

function bindDanmaku(wrapped, api) {
    const danmakus = new Map();
    wrapped.startDanmaku = async function(id, token) {
        const stop = await api.danmaku(id, item => {
            if (!item || typeof item !== 'object' || Array.isArray(item)) throw new TypeError('Danmaku must be an object');
            host.emitDanmaku(token, item);
        });
        if (typeof stop !== 'function') throw new TypeError('danmaku must return a stop function');
        danmakus.set(token, stop);
    };
    wrapped.stopDanmaku = async function(token) {
        const stop = danmakus.get(token);
        danmakus.delete(token);
        if (stop) await stop();
    };
    async function destroy() {
        const failures = [];
        for (const token of danmakus.keys()) {
            try {
                await wrapped.stopDanmaku(token);
            } catch (error) {
                failures.push(error);
            }
        }
        try {
            await api.destroy();
        } catch (error) {
            failures.push(error);
        }
        if (failures.length) throw failures[0];
    }

    Object.defineProperty(wrapped, 'destroy', {value: destroy, writable: true, configurable: true, enumerable: true});
}
