/** The colour of a strategy's n-th line, on the chart and in its legend. */
export const lineColour = (n: number): string => ["--brand", "--warn", "--medium", "--control-line"][n % 4]!;
