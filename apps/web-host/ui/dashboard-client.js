/* The same versioned client can run against the embedded host or an offline fixture. */
(function () {
  'use strict';
  const VERSION = 1;

  function connect(transport) {
    if (!transport || !transport.startup || transport.startup.apiVersion !== VERSION) {
      throw new Error('Unsupported QuotaMochi main-window protocol');
    }
    return Object.freeze({
      request(action) {
        return transport.request(action).then(function (value) {
          if (action.type === 'state' && (!value || value.apiVersion !== VERSION || !Array.isArray(value.items))) {
            throw new Error('Unexpected QuotaMochi dashboard response');
          }
          return value;
        });
      }
    });
  }

  function history(trend) {
    const source = trend || {};
    function points(list) {
      return list && list.map(function (point) { return [Date.parse(point[0]), point[1]]; });
    }
    return {
      pts: points(source.points) || [],
      forecast: points(source.forecast) || null,
      exhaustAt: source.exhaustAt ? Date.parse(source.exhaustAt) : null,
      recentUsed: source.recentUsed ?? null,
      recentSeconds: source.recentSeconds ?? null,
      synthetic: false
    };
  }

  // Wire data already contains resolved groups, remaining percentages and quota statuses.
  function rows(items, now) {
    const statuses = { unknown: 'missing', good: 'healthy' };
    return items.map(function (row, index) {
      const series = {};
      const windows = row.windows.map(function (window) {
        const trend = history(window.trend);
        const leftMin = window.resetAt ? Math.max(0, (Date.parse(window.resetAt) - now) / 60000) : null;
        const predictMin = trend.exhaustAt ? Math.max(0, (trend.exhaustAt - now) / 60000) : null;
        const beforeReset = predictMin != null && leftMin != null && predictMin < leftMin;
        series[window.key] = trend;
        return Object.assign({}, window, {
          status: statuses[window.status] || window.status,
          delta: trend.recentUsed || 0,
          slope: trend.recentSeconds > 0 ? trend.recentUsed * 60 / trend.recentSeconds : 0,
          leftMin,
          predictMin,
          risk: window.pct == null ? Infinity : window.pct === 0 ? -1 : beforeReset ? Math.min(999, predictMin) : 1000 + window.pct
        });
      });
      const known = windows.filter(function (window) { return window.pct != null; });
      const binding = known.reduce(function (lowest, window) {
        return !lowest || window.risk < lowest.risk ? window : lowest;
      }, null);
      return Object.assign({}, row, {
        windows,
        series,
        binding,
        risk: binding ? binding.risk : Infinity,
        shapeIndex: index,
        hasMonthly: windows.some(function (window) { return window.key === '1m'; })
      });
    });
  }
  window.QuotaMochiApi = Object.freeze({ VERSION, connect, rows });
})();
