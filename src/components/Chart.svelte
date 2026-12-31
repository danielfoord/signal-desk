<script lang="ts">
  import { untrack } from "svelte";
  import {
    CandlestickSeries,
    createChart,
    createSeriesMarkers,
    HistogramSeries,
    LineSeries,
    LineStyle,
    type IChartApi,
    type UTCTimestamp,
  } from "lightweight-charts";
  import { minutesOf, utc } from "../lib/format";
  import { lineColour, overlays } from "../lib/overlays";
  import type { Candle, ChartView, Drawing, LiveChart } from "../lib/types";

  let {
    view,
    live,
    drawings,
    show,
  }: { view: ChartView; live: LiveChart | null; drawings: Drawing[]; show: { sma: boolean; volume: boolean; rsi: boolean } } = $props();
  let element: HTMLDivElement;
  /** Puts the candles that haven't closed after the others, or takes them away. */
  let grow: (live: LiveChart | null) => void = () => {};
  /** Of the RSI pane. The legend goes by it. */
  const RSI = 104;
  /** The last candle that is drawn. */
  let end = "";
  /** How far the chart was zoomed and scrolled, for the next one of the same candles. */
  let looked: { of: string; end: string; spacing: number; position: number; bars: number } | null = null;

  const at = (time: string) => (utc(time).getTime() / 1000) as UTCTimestamp;

  // Rebuilt on every change but a price: a few hundred candles cost nothing, and there is no state to fall out of step.
  $effect(() => {
    const of = `${view.symbol} ${view.timeframe}`;
    const colour = (name: string) => getComputedStyle(element).getPropertyValue(name).trim();
    let size: ResizeObserver;
    const paint = () => {
      const chart = createChart(element, {
        autoSize: true,
        layout: {
          background: { color: colour("--bg") },
          textColor: colour("--muted"),
          fontFamily: "'IBM Plex Mono', monospace",
          fontSize: 11,
          attributionLogo: true,
          panes: { separatorColor: colour("--line"), separatorHoverColor: colour("--raised") },
        },
        grid: { vertLines: { color: colour("--line") }, horzLines: { color: colour("--line") } },
        timeScale: { timeVisible: minutesOf(view.timeframe) < 1440, borderColor: colour("--line"), rightOffset: 4 },
        rightPriceScale: { borderColor: colour("--line") },
      });
      const precision = (view.candles.at(-1)?.close ?? 100) < 10 ? 5 : 2;
      const candles = chart.addSeries(CandlestickSeries, {
        upColor: colour("--buy"),
        downColor: colour("--sell"),
        wickUpColor: colour("--buy"),
        wickDownColor: colour("--sell"),
        borderVisible: false,
        priceFormat: { type: "price", precision, minMove: 1 / 10 ** precision },
      });
      const closed = view.candles.map((c) => ({ ...c, time: at(c.time) }));
      candles.setData(closed);
      const bar = (c: Candle) => ({ time: at(c.time), value: c.volume, color: `${colour(c.close >= c.open ? "--buy" : "--sell")}52` });
      // Forex has no volume to show.
      const volume =
        show.volume && view.candles.some((c) => c.volume > 0)
          ? chart.addSeries(HistogramSeries, { priceScaleId: "volume", priceLineVisible: false, lastValueVisible: false })
          : null;
      if (volume) {
        chart.priceScale("volume").applyOptions({ scaleMargins: { top: 0.86, bottom: 0 } });
        volume.setData(view.candles.map(bar));
      }
      const lastClosed = view.candles.at(-1)?.time ?? "";
      const before = looked;
      end = lastClosed;
      grow = (live) => {
        // Those that closed since the chart was made are on their way. Without them there would be a hole.
        if (live && (live.closed ?? "") > end) return;
        if (!live?.candles.length && end !== lastClosed) {
          candles.setData(closed);
          volume?.setData(view.candles.map(bar));
          end = lastClosed;
        }
        for (const c of live?.candles ?? []) {
          if (c.time < end || c.time === lastClosed) continue;
          candles.update({ ...c, time: at(c.time) });
          volume?.update(bar(c));
          end = c.time;
        }
      };
      const line = (values: (number | null)[], color: string, pane = 0) => {
        const series = chart.addSeries(LineSeries, { color, lineWidth: 1, priceLineVisible: false, lastValueVisible: false }, pane);
        // The piece that leaves a point has its colour: none across a gap.
        series.setData(
          values.flatMap((value, i) => (value == null ? [] : [{ time: at(view.candles[i]!.time), value, ...(values[i + 1] == null && { color: "transparent" }) }])),
        );
        return series;
      };
      if (show.sma) {
        view.lines.forEach((l, i) => line(l.values, colour(lineColour(i))));
      }
      if (show.rsi) {
        const rsi = line(view.rsi, colour("--brand"), 1);
        for (const level of [30, 70]) {
          rsi.createPriceLine({ price: level, color: colour("--line"), lineStyle: LineStyle.Dashed, lineWidth: 1, title: "" });
        }
      }
      const drawn = overlays(drawings);
      for (const l of drawn.lines) {
        candles.createPriceLine({ price: l.price, title: l.title, color: colour("--claude"), lineStyle: LineStyle.Dashed, lineWidth: 1 });
      }
      for (const segment of drawn.segments) {
        chart
          .addSeries(LineSeries, { color: colour("--claude"), lineWidth: 2, title: segment.title, lastValueVisible: false })
          .setData(segment.points.map((p) => ({ time: at(p.time), value: p.value })));
      }
      const first = view.candles[0]?.time ?? "";
      createSeriesMarkers(
        candles,
        [
          ...view.marks
            .filter((m) => m.time >= first)
            .map((m) => ({
              time: at(m.time),
              position: m.action === "BUY" ? ("belowBar" as const) : ("aboveBar" as const),
              shape: m.exits ? ("circle" as const) : m.action === "BUY" ? ("arrowUp" as const) : ("arrowDown" as const),
              color: colour(m.exits ? "--ink" : m.action === "BUY" ? "--buy" : "--sell"),
              text: m.exits ? "EXIT" : m.action,
            })),
          ...drawn.markers.map((m) => ({
            time: at(m.time),
            position: "atPriceMiddle" as const,
            price: m.price,
            shape: "circle" as const,
            color: colour("--claude"),
            text: m.text,
          })),
        ].sort((a, b) => a.time - b.time),
      );
      const forming = untrack(() => live?.candles ?? []);
      untrack(() => grow(live));
      if (before?.of === of) {
        const more = [...view.candles, ...forming.filter((c) => c.time > lastClosed && c.time <= end)].filter((c) => c.time > before.end).length;
        chart.timeScale().applyOptions({ barSpacing: before.spacing });
        // Whoever looks at older candles keeps those, unless more came since than there is room for. Anyone else sees the latest.
        if (before.position >= 0) chart.timeScale().scrollToPosition(before.position, false);
        else if (more < before.bars) chart.timeScale().scrollToPosition(before.position - more, false);
      }
      // The chart shares its height out by proportion. This hears of every size, the first too, right after the chart does.
      size = new ResizeObserver(() => chart.panes()[1]?.setHeight(RSI));
      size.observe(element);
      return chart;
    };
    const leave = (chart: IChartApi) => {
      const scale = chart.timeScale();
      const spacing = scale.options().barSpacing;
      looked = { of, end, spacing, position: scale.scrollPosition(), bars: scale.width() / spacing };
      size.disconnect();
      chart.remove();
    };
    let chart = paint();
    // The colours come from the theme.
    const theme = new MutationObserver(() => {
      leave(chart);
      chart = paint();
    });
    theme.observe(document.documentElement, { attributeFilter: ["data-theme"] });
    return () => {
      theme.disconnect();
      leave(chart);
    };
  });

  $effect(() => grow(live));
</script>

<div bind:this={element} class="chart"></div>

<style>
  .chart { flex: 1; min-height: 0; }
  /* The chart library lays itself out with a table, which must not look like one of ours. */
  .chart :global(td) { height: 0; padding: 0; border: 0; }
</style>
