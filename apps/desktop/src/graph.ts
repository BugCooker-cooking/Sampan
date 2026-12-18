// Where the commits of a history are drawn, and the lines between them.

export interface Line {
  column: number;
  colour: number;
}

/** One row of the drawing. Lines go from its top edge to its bottom edge. */
export interface GraphRow {
  column: number;
  colour: number;
  /** Lines that end at the commit, by the column they come from. */
  from: Line[];
  /** Lines that start at the commit, by the column they go to. */
  to: Line[];
  /** Lines that only pass. */
  past: Line[];
  width: number;
}

/** Every line goes straight down until it reaches the commit it waits for. */
export function layOut(commits: readonly { id: string; parents: readonly string[] }[]): GraphRow[] {
  const lanes: ({ id: string; colour: number } | null)[] = [];
  let colours = 0;
  const free = () => {
    const at = lanes.indexOf(null);
    return at < 0 ? lanes.length : at;
  };
  return commits.map(({ id, parents }) => {
    const from = lanes.flatMap((lane, column) => (lane?.id === id ? [{ column, colour: lane.colour }] : []));
    const { column, colour } = from[0] ?? { column: free(), colour: colours++ };
    for (const line of from) lanes[line.column] = null;
    const past = lanes.flatMap((lane, at) => (lane ? [{ column: at, colour: lane.colour }] : []));
    const to = parents.map((parent, nth) => {
      // A merge can join a line that goes there already.
      const known = nth > 0 ? lanes.findIndex((lane) => lane?.id === parent) : -1;
      const line = known >= 0 ? { column: known, colour: lanes[known]!.colour } : nth === 0 ? { column, colour } : { column: free(), colour: colours++ };
      lanes[line.column] = { id: parent, colour: line.colour };
      return line;
    });
    while (lanes.length > 0 && !lanes.at(-1)) lanes.pop();
    return { column, colour, from, to, past, width: 1 + Math.max(column, ...[...from, ...to, ...past].map((line) => line.column)) };
  });
}
