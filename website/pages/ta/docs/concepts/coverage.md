---
title: "Coverage"
description: "record ஆன cases original-ல எவ்வளவை run பண்ணுச்சுங்கிறது, TypeScript/JavaScript-க்காக record மற்றும் gate மூலமா report செய்யப்படுது."
---

# Coverage

`diff` pass ஆகுதுன்னா, port record ஆன எல்லா case-ஐயும் match பண்ணுதுன்னு அர்த்தம். அந்த cases original-ல எவ்வளவை run பண்ணுச்சுன்னு Coverage சொல்லும்; அதனால recording எதை cover பண்ணலைன்னு உங்களுக்குத் தெரியும்.

TypeScript/JavaScript-க்கு, `record` V8-ஓட coverage-ல இருந்து cases run பண்ணின original-ஓட lines-ஐ அளக்கும், மேலும் `gate` அதை ஒரு passing, informational check-ஆ print பண்ணும்: reach ஆன lines-ஓட பங்கு, மற்றும் அதிக lines miss ஆன files. மத்த மொழிகள் இன்னும் இதை அளக்கல.

Fuse.js-ல, unit import பண்ற lines-ல 81%-ஐ cases run பண்ணுச்சு ([status](/docs/project/status)).

## இதை உயர்த்துறது

Cases எப்பவுமே reach பண்ணாத lines என்பது யாரும் check பண்ணாத behavior. அவற்றை reach பண்ண:

- `record --from-tests -- <test command>`, original-ஓட சொந்த test suite பண்ற ஒவ்வொரு call-ஐயும் record பண்ண;
- `record --inputs`, generate பண்ணினவை miss பண்ற paths-ஐ எடுக்குற உண்மையான inputs கூட (structured arguments, domain strings).

[Record](/docs/concepts/record) மற்றும் [இதால எதைப் பிடிக்க முடியாது](/docs/concepts/limits) பாருங்க.
