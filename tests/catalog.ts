/** A few messages with the shapes the tests need; not a real dictionary. */
import type { BodyItem, PrefabMessage } from "../src/types/session";

let seq = 0;
const item = (type: string, name = "", children: BodyItem[] = []): BodyItem => ({
  id: `i${seq++}`,
  type,
  name,
  value: "",
  children,
});
const list = (...children: BodyItem[]) => item("L", "", children);

function msg(
  stream: number,
  func: number,
  direction: "H->E" | "H<-E",
  title: string,
  body: BodyItem | null,
): PrefabMessage {
  return {
    id: `s${stream}f${func}-${direction === "H->E" ? "h" : "e"}`,
    messageName: title,
    description: title,
    pairName: `S${stream}F${func % 2 ? func : func - 1}`,
    stream,
    function: func,
    direction,
    wait: func % 2 === 1,
    autoReply: false,
    noLogging: false,
    bodySml: "",
    bodyTree: body ? [body] : [],
  };
}

export const messages: PrefabMessage[] = [
  msg(1, 13, "H->E", "Establish Communications", list()),
  msg(1, 14, "H<-E", "Establish Communications Ack", list(item("B", "COMMACK"), list())),
  msg(2, 41, "H->E", "Host Command Send", list(item("A", "RCMD"), list())),
  msg(2, 42, "H<-E", "Host Command Ack", list(item("B", "HCACK"), list())),
  msg(6, 11, "H<-E", "Event Report Send", list(item("U4", "DATAID"), item("U4", "CEID"), item("A", "CLOCK"))),
  msg(6, 12, "H->E", "Event Report Ack", item("B", "ACKC6")),
];
