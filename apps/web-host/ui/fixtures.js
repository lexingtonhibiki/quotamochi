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
      { id: 'indigo', zh: '靛', en: 'Indigo', light: '#3651D6', dark: '#8EA2FF' },
      { id: 'sky', zh: '天', en: 'Sky', light: '#1769C2', dark: '#6CB8FF' },
      { id: 'teal', zh: '青', en: 'Teal', light: '#0B7676', dark: '#4FD1C5' },
      { id: 'pine', zh: '松', en: 'Pine', light: '#2E7D32', dark: '#6FD98A' },
      { id: 'moss', zh: '苔', en: 'Moss', light: '#5A7A12', dark: '#B5DB5C' },
      { id: 'violet', zh: '紫', en: 'Violet', light: '#6A43D9', dark: '#B79CFF' },
      { id: 'rose', zh: '玫', en: 'Rose', light: '#B8235A', dark: '#FF8DB5' },
      { id: 'chestnut', zh: '栗', en: 'Chestnut', light: '#8F4A2B', dark: '#F0A97F' },
      { id: 'stone', zh: '石', en: 'Stone', light: '#4B5563', dark: '#AEB7C4' },
      { id: 'ink', zh: '墨', en: 'Ink', light: '#23262B', dark: '#E6E8EC' }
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
    toastMs: 4000,

    /* 内置积分池元数据（与 crates/quota-core/src/credits.rs::BUILTIN_CREDIT_POOLS 1:1 对齐） */
    creditPoolDescriptors: {
      'openai-credits': {
        poolId: 'openai-credits',
        provider: 'openai-credits',
        label: 'OpenAI API',
        shortLabel: 'OA',
        unit: 'USD',
        scale: 2,
        supportsWebSync: true,
        browserDir: 'openai-browser',
        consoleUrl: 'https://platform.openai.com/settings/organization/billing/credit-grants',
        deductionOrder: null
      },
      'workbuddy-ai': {
        poolId: 'workbuddy-ai',
        provider: 'workbuddy',
        label: 'WorkBuddy',
        shortLabel: 'WB',
        unit: 'credit',
        scale: 2,
        supportsWebSync: false,
        browserDir: 'credit-browsers/workbuddy-ai',
        consoleUrl: 'https://www.workbuddy.ai/profile/plans-usage',
        deductionOrder: '模型专属优先 → 临期优先 → 同到期日基础优先'
      },
      'workbuddy-cn': {
        poolId: 'workbuddy-cn',
        provider: 'workbuddy',
        label: 'WorkBuddy CN',
        shortLabel: 'WB',
        unit: 'credit',
        scale: 2,
        supportsWebSync: false,
        browserDir: 'credit-browsers/workbuddy-cn',
        consoleUrl: 'https://www.workbuddy.cn/profile/plans-usage',
        deductionOrder: '模型专属优先 → 临期优先 → 同到期日基础优先'
      },
      'trae-ai-credits': {
        poolId: 'trae-ai-credits',
        provider: 'trae-ai',
        label: 'Trae',
        shortLabel: 'TR',
        unit: 'USD',
        scale: 2,
        supportsWebSync: false,
        browserDir: 'credit-browsers/trae-ai-credits',
        consoleUrl: 'https://www.trae.ai/account-setting#usage',
        deductionOrder: '优先扣基础美元额度 → 赠送美元额度 → 即用即付 (每 $3 结算)'
      },
      'trae-cn-credits': {
        poolId: 'trae-cn-credits',
        provider: 'trae-cn',
        label: 'Trae CN',
        shortLabel: 'TC',
        unit: 'credit',
        scale: 0,
        supportsWebSync: false,
        browserDir: 'credit-browsers/trae-cn-credits',
        consoleUrl: 'https://www.trae.cn/dashboard',
        deductionOrder: '临期优先；同到期日优先扣奖励积分 > 会员积分 > 增购积分'
      }
    },

    /* 合成演示积分池（供主题预览与演示模式展示，不含任何真实用户数据） */
    creditPools: (function () {
      var now = Date.now();
      function isoDay(offsetDays) {
        var d = new Date(now + offsetDays * 86400000);
        var y = d.getFullYear();
        var m = d.getMonth() + 1;
        var day = d.getDate();
        return y + '-' + (m < 10 ? '0' : '') + m + '-' + (day < 10 ? '0' : '') + day;
      }
      var recordedAt = new Date(now - 2 * 60000).toISOString();
      var oaSoon = isoDay(5);
      var oaLater = isoDay(180);
      var wbMonthEnd = isoDay(14);
      var wbPlan = isoDay(26);
      var tcCheckin = isoDay(12);
      var tcPlan = isoDay(24);
      return [
        {
          poolId: 'openai-credits',
          provider: 'openai-credits',
          label: 'OpenAI API',
          shortLabel: 'OA',
          organization: 'Acme Research',
          unit: 'USD',
          scale: 2,
          automatic: true,
          supportsWebSync: true,
          consoleUrl: 'https://platform.openai.com/settings/organization/billing/credit-grants',
          browserDir: 'openai-browser',
          deductionOrder: null,
          enabled: true,
          widget: true,
          pending: false,
          syncStatus: 'synced',
          error: null,
          totalMinor: 10000,
          remainingMinor: 7500,
          remainingTextZh: '$75.00',
          remainingTextEn: '$75.00',
          totalTextZh: '$100.00',
          totalTextEn: '$100.00',
          pct: 75,
          exhausted: false,
          available: true,
          activeLotCount: 2,
          expiredLotCount: 0,
          lots: [
            {
              lotId: 'demo-oa-1',
              source: 'grant',
              scope: null,
              totalMinor: 2500,
              remainingMinor: 2500,
              remainingTextZh: '$25.00',
              remainingTextEn: '$25.00',
              totalTextZh: '$25.00',
              totalTextEn: '$25.00',
              pct: 100,
              receivedOn: isoDay(-25),
              effectiveAt: null,
              expiry: { kind: 'date', date: oaSoon },
              status: 'expiring_soon',
              daysLeft: 5
            },
            {
              lotId: 'demo-oa-2',
              source: 'grant',
              scope: null,
              totalMinor: 7500,
              remainingMinor: 5000,
              remainingTextZh: '$50.00',
              remainingTextEn: '$50.00',
              totalTextZh: '$75.00',
              totalTextEn: '$75.00',
              pct: 66.7,
              receivedOn: isoDay(-10),
              effectiveAt: null,
              expiry: { kind: 'date', date: oaLater },
              status: 'active',
              daysLeft: 180
            }
          ],
          nearestExpiry: {
            expiry: { kind: 'date', date: oaSoon },
            expiringMinor: 2500,
            daysLeft: 5,
            partial: true
          },
          urgency: 'soon',
          freshness: 'fresh',
          stale: false,
          recordedAt: recordedAt,
          lotSumMismatch: false
        },
        {
          poolId: 'workbuddy-ai',
          provider: 'workbuddy',
          label: 'WorkBuddy',
          shortLabel: 'WB',
          organization: null,
          unit: 'credit',
          scale: 2,
          automatic: false,
          supportsWebSync: false,
          consoleUrl: 'https://www.workbuddy.ai/profile/plans-usage',
          browserDir: 'credit-browsers/workbuddy-ai',
          deductionOrder: '模型专属优先 → 临期优先 → 同到期日基础优先',
          enabled: true,
          widget: true,
          pending: false,
          syncStatus: 'idle',
          error: null,
          totalMinor: 300000,
          remainingMinor: 240000,
          remainingTextZh: '2,400 积分',
          remainingTextEn: '2,400 credits',
          totalTextZh: '3,000 积分',
          totalTextEn: '3,000 credits',
          pct: 80,
          exhausted: false,
          available: true,
          activeLotCount: 2,
          expiredLotCount: 0,
          lots: [
            {
              lotId: 'demo-wb-1',
              source: 'checkin',
              scope: null,
              totalMinor: 50000,
              remainingMinor: 40000,
              remainingTextZh: '400 积分',
              remainingTextEn: '400 credits',
              totalTextZh: '500 积分',
              totalTextEn: '500 credits',
              pct: 80,
              receivedOn: isoDay(-5),
              effectiveAt: null,
              expiry: { kind: 'date', date: wbMonthEnd },
              status: 'active',
              daysLeft: 14
            },
            {
              lotId: 'demo-wb-2',
              source: 'plan_base',
              scope: null,
              totalMinor: 250000,
              remainingMinor: 200000,
              remainingTextZh: '2,000 积分',
              remainingTextEn: '2,000 credits',
              totalTextZh: '2,500 积分',
              totalTextEn: '2,500 credits',
              pct: 80,
              receivedOn: isoDay(-4),
              effectiveAt: null,
              expiry: { kind: 'date', date: wbPlan },
              status: 'active',
              daysLeft: 26
            }
          ],
          nearestExpiry: {
            expiry: { kind: 'date', date: wbMonthEnd },
            expiringMinor: 40000,
            daysLeft: 14,
            partial: true
          },
          urgency: 'normal',
          freshness: 'manual',
          stale: false,
          recordedAt: recordedAt,
          lotSumMismatch: false
        },
        {
          poolId: 'trae-ai-credits',
          provider: 'trae-ai',
          label: 'Trae',
          shortLabel: 'TR',
          organization: null,
          unit: 'USD',
          scale: 2,
          automatic: false,
          supportsWebSync: false,
          consoleUrl: 'https://www.trae.ai/account-setting#usage',
          browserDir: 'credit-browsers/trae-ai-credits',
          deductionOrder: '优先扣基础美元额度 → 赠送美元额度 → 即用即付 (每 $3 结算)',
          enabled: false,
          widget: false,
          pending: false,
          syncStatus: 'idle',
          error: null,
          totalMinor: null,
          remainingMinor: null,
          remainingTextZh: null,
          remainingTextEn: null,
          totalTextZh: null,
          totalTextEn: null,
          pct: null,
          exhausted: false,
          available: false,
          activeLotCount: 0,
          expiredLotCount: 0,
          lots: [],
          nearestExpiry: null,
          urgency: 'unknown',
          freshness: 'manual',
          stale: false,
          recordedAt: null,
          lotSumMismatch: false
        },
        {
          poolId: 'trae-cn-credits',
          provider: 'trae-cn',
          label: 'Trae CN',
          shortLabel: 'TC',
          organization: null,
          unit: 'credit',
          scale: 0,
          automatic: false,
          supportsWebSync: false,
          consoleUrl: 'https://www.trae.cn/dashboard',
          browserDir: 'credit-browsers/trae-cn-credits',
          deductionOrder: '临期优先；同到期日优先扣奖励积分 > 会员积分 > 增购积分',
          enabled: true,
          widget: true,
          pending: false,
          syncStatus: 'idle',
          error: null,
          totalMinor: 4000,
          remainingMinor: 3200,
          remainingTextZh: '3,200 积分',
          remainingTextEn: '3,200 credits',
          totalTextZh: '4,000 积分',
          totalTextEn: '4,000 credits',
          pct: 80,
          exhausted: false,
          available: true,
          activeLotCount: 2,
          expiredLotCount: 0,
          lots: [
            {
              lotId: 'demo-tc-1',
              source: 'checkin',
              scope: null,
              totalMinor: 200,
              remainingMinor: 200,
              remainingTextZh: '200 积分',
              remainingTextEn: '200 credits',
              totalTextZh: '200 积分',
              totalTextEn: '200 credits',
              pct: 100,
              receivedOn: isoDay(-3),
              effectiveAt: null,
              expiry: { kind: 'date', date: tcCheckin },
              status: 'active',
              daysLeft: 12
            },
            {
              lotId: 'demo-tc-2',
              source: 'plan_base',
              scope: null,
              totalMinor: 3800,
              remainingMinor: 3000,
              remainingTextZh: '3,000 积分',
              remainingTextEn: '3,000 credits',
              totalTextZh: '3,800 积分',
              totalTextEn: '3,800 credits',
              pct: 78.9,
              receivedOn: isoDay(-6),
              effectiveAt: null,
              expiry: { kind: 'date', date: tcPlan },
              status: 'active',
              daysLeft: 24
            }
          ],
          nearestExpiry: {
            expiry: { kind: 'date', date: tcCheckin },
            expiringMinor: 200,
            daysLeft: 12,
            partial: true
          },
          urgency: 'normal',
          freshness: 'manual',
          stale: false,
          recordedAt: recordedAt,
          lotSumMismatch: false
        }
      ];
    })()
  };
})();
