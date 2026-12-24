export default {
  render(ctx) {
    const next = ctx.queue.next.slice(0, ctx.config.count);
    return column({ gap: 1, pad: 2 }, [
      text("NEXT UP", { role: "label" }),
      ...next.map((t) => row({ gap: 1, press: "jump:" + t.id }, [cover(t.cover, { size: 4 }), text(t.title, { lines: 1 })])),
    ]);
  },
  onPress(id, ctx) { if (id.startsWith("jump:")) ctx.do("queue.jump", { item: Number(id.slice(5)) }); },
};
