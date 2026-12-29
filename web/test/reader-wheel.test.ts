import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createGestures, type Edges, EVERY_EDGE, type Step } from "../src/reader/wheel.ts";

const MIDDLE: Edges = { start: false, end: false };
const TOP: Edges = { start: true, end: false };
const BOTTOM: Edges = { start: false, end: true };

// A touchpad: many small steps that fade out, every 8 ms.
const momentum = Array.from({ length: 60 }, (_, index) => ({ delta: 40 * 0.93 ** index, time: index * 8 }));

const play = (events: { delta: number; time: number }[], edges: (index: number) => Edges) => {
  const step = createGestures();
  return events.map(({ delta, time }, index) => step(delta, time, edges(index)));
};
const count = (steps: Step[], wanted: Step) => steps.filter((step) => step === wanted).length;

describe("gestos da roda", () => {
  it("deixa o capítulo rolar em qualquer gesto fora das bordas", () => {
    const steps = play([{ delta: 1, time: 0 }, ...momentum], () => MIDDLE);
    assert.equal(count(steps, "free"), steps.length);
  });

  it("passa a borda uma vez e segura o impulso que sobra", () => {
    const steps = play(momentum, () => BOTTOM);
    assert.equal(steps[0], "turn");
    assert.equal(count(steps, "hold"), steps.length - 1);
  });

  it("não passa a borda com o gesto que chegou até ela", () => {
    const steps = play(momentum, (index) => (index < 20 ? MIDDLE : BOTTOM));
    assert.equal(count(steps, "turn"), 0);
  });

  it("passa a borda depois de uma pausa", () => {
    const step = createGestures();
    assert.equal(step(100, 0, MIDDLE), "free");
    assert.equal(step(100, 150, BOTTOM), "free");
    assert.equal(step(100, 301, BOTTOM), "turn");
  });

  it("cada borda vale só para a sua direção", () => {
    const step = createGestures();
    assert.equal(step(30, 0, TOP), "free");
    assert.equal(step(-30, 1000, TOP), "turn");
    assert.equal(step(-30, 2000, BOTTOM), "free");
  });

  it("nas páginas, cada gesto vira uma página, curto ou longo", () => {
    assert.deepEqual(
      play([{ delta: 2, time: 0 }], () => EVERY_EDGE),
      ["turn"],
    );
    assert.equal(
      count(
        play(momentum, () => EVERY_EDGE),
        "turn",
      ),
      1,
    );
  });

  it("nas páginas, inverter a direção começa outro gesto", () => {
    const step = createGestures();
    assert.equal(step(40, 0, EVERY_EDGE), "turn");
    assert.equal(step(20, 10, EVERY_EDGE), "hold");
    assert.equal(step(-40, 20, EVERY_EDGE), "turn");
    assert.equal(step(-20, 30, EVERY_EDGE), "hold");
  });

  it("ignora um passo sem movimento", () => {
    const step = createGestures();
    assert.equal(step(0, 0, EVERY_EDGE), "free");
    assert.equal(step(10, 5, EVERY_EDGE), "turn");
    assert.equal(step(0, 10, EVERY_EDGE), "hold");
  });
});
