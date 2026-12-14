/* QuotaMochi · 双端共用夹具（总稿 §4 样例对照、§7.1 速率表）
 * 与 apps/native/src/ui/format.rs、rate.rs 的测试使用同一组数值；
 * 集成人员可在两侧各跑一次同一组断言，核对漂移。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});

  QM.fixtures = {
    /* 窗口权重：速率先乘权重再分档（总稿 §0.6） */
    windowWeight: { '5h': 1.0, '1w': 0.4, '1m': 0.25, other: 0.7 },

    /* 分档阈值（加权速率 rw，%/min）；灵敏度 s 作用为阈值 ÷ s */
    tiers: [
      { id: 'rest', at: 0.0 },
      { id: 'light', at: 0.05 },
      { id: 'fast', at: 0.33 },
      { id: 'extreme', at: 1.0 }
    ],
    /* 降档需要连续 2 个样本都低于阈值的 80% */
    downHysteresis: { samples: 2, factor: 0.8 },
    /* 单次冲击门槛：下降量 ≥ max(0.2%, API 精度一格) */
    impactFloor: 0.2,
    /* 重置跳变：值上升超过 5 个点，或恢复时间翻转 */
    resetRise: 5,
    /* EMA α = 0.5（约等于最近 3 个样本） */
    emaAlpha: 0.5,

    /* 各档参数（总稿 §7.2） */
    tierParams: {
      light: { k: 1.5, cap: 3, float: 'drop1', ring: false, maxMs: 760 },
      fast: { k: 3, cap: 8, float: 'always', ring: false, maxMs: 900 },
      extreme: { k: 5, cap: 16, float: 'bold', ring: true, maxMs: 1150 }
    },

    /* 粒子池：悬浮窗 48，Web 96 */
    pool: { web: 96, native: 48 },
    /* 同一样本多条下降：按行序错开 60ms，最多 4 条完整冲击 */
    stagger: { ms: 60, full: 4 },

    /* 时间格式（总稿 §3.5） */
    span: [
      { under: 3600000, sample: '43m' },
      { under: 86400000, sample: '1h23m' },
      { under: Infinity, sample: '6d15h' }
    ],

    /* 账号色板（10 对，避开琥珀与朱红） */
    palette: [
      { id: 'indigo', zh: '靛', light: '#3651D6', dark: '#8EA2FF' },
      { id: 'sky', zh: '天', light: '#1769C2', dark: '#6CB8FF' },
      { id: 'teal', zh: '青', light: '#0B7676', dark: '#4FD1C5' },
      { id: 'pine', zh: '松', light: '#2E7D32', dark: '#6FD98A' },
      { id: 'moss', zh: '苔', light: '#5A7A12', dark: '#B5DB5C' },
      { id: 'violet', zh: '紫', light: '#6A43D9', dark: '#B79CFF' },
      { id: 'rose', zh: '玫', light: '#B8235A', dark: '#FF8DB5' },
      { id: 'chestnut', zh: '栗', light: '#8F4A2B', dark: '#F0A97F' },
      { id: 'stone', zh: '石', light: '#4B5563', dark: '#AEB7C4' },
      { id: 'ink', zh: '墨', light: '#23262B', dark: '#E6E8EC' }
    ],

    /* 自定义色派生（总稿 §3.3） */
    derive: {
      light: { lMin: 0.45, lMax: 0.58, cMax: 0.17 },
      dark: { lMin: 0.72, lMax: 0.84, cMax: 0.17 },
      /* 色相落在琥珀或朱红区间且 C > 0.10 时提示「与状态色接近」 */
      amber: [60, 90],
      vermilion: [20, 40],
      chromaWarn: 0.1
    },

    /* 采样间隔吸附值（总稿 §5.4） */
    intervalStops: [10, 15, 20, 30, 45, 60],

    /* 阈值约束：危急 ≤ 预警 − 5 */
    thresholdGap: 5,

    /* 焦点卡迟滞：候选需连续 2 个样本比当前高 20% */
    focusHysteresis: { samples: 2, factor: 1.2 },

    /* 撤销窗口 */
    undoMs: 10000,
    /* 吐司时长 */
    toastMs: 4000
  };
})();
