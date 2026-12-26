const NativeDate = Date
globalThis.Date=class extends NativeDate {
  constructor(...args){super(...(args.length ? args : [Date.now()]))}
  static now(){return NativeDate.parse('2026-01-02T03:04:05.678Z')}
}
