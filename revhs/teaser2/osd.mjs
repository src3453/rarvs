// RARVS のプリセット「据え置きデッキ (漢字、動作で切り替え)」の OSD を、そのまま JSON で書き出す
import { programs } from "../../src/lib/osdPrograms.ts";

const preset = programs((_, ja) => ja).find((e) => e.key === "osdEd.program.deckKanji");
console.log(JSON.stringify({ enabled: false, mode: "composite", markup: "", ...preset.build() }));
