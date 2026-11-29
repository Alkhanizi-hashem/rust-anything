---
title: "Ruby"
description: "original modules-க்கு கீழ ஒரு magnus extension வழியா Ruby module functions-ஐ Rust-க்கு port பண்ணுங்க."
---

# Ruby

| | |
| --- | --- |
| Unit | module functions கொண்ட ஒரு file அல்லது ஒரு folder |
| Bridge | original modules-க்கு கீழ ஒரு magnus extension |
| Record மற்றும் replay செய்றது | generate செய்யப்பட்ட Ruby driver |
| தேவைப்படுவது | Ruby 3+ |
| நிலை | Ruby 3.3-ல இருந்து `shellwords.rb`-ல verify செய்யப்பட்டது: 1,617/1,617 (446 raise), gate pass ஆகுது |

Types YARD tags-ல இருந்து வரும்; numbers-ஆ பயன்படுத்துற untyped parameters numbers-ன்னு infer பண்ணப்படும். Batches என்பது `Mod::FnBatch.new(items)`, மேலும் batch items எந்த value-ஆவும் இருக்கலாம்.

## ஒரு port சரியா செய்ய வேண்டியவை

- `downcase` ஒவ்வொரு character-ஐயும் Rust-ஓட final-sigma rule இல்லாம தனியா lower பண்ணும்.
- `Array#sum` Kahan-Babuska summation பயன்படுத்தி integer 0-ல இருந்து start ஆகும், அதனால `[-0.0].sum` என்பது `0.0`.
- `Float#to_s` 1e15-ல இருந்து மேல exponent form பயன்படுத்தும் (`1e15.to_s` என்பது `1.0e+15`, `1e14.to_s` என்பது `100000000000000.0`); arrays-க்குள்ள `nil.inspect` என்பது `nil`.
- Dynamic typing-க்கு code அதிகம் செலவாகும்: `shellescape` எதையும் ஏத்துக்கிறதால, `shellwords` port numbers, nil, arrays மற்றும் hashes-க்கான Ruby-யோட `to_s` மற்றும் `inspect`-ஐ reimplement பண்ணுது.

## வேகம்

Interpreter ரொம்ப மெதுவா இருக்கிறதால சின்ன functions கூட ஜெயிக்கும். `shellwords`-ல, `bench` port ஒரு call-க்கு Ruby-ஐ விட **4.4x வேகமா** இருக்குன்னு அளந்தது (ஒரு function-க்கு 3.6-7x). 4 cores-ல batches-ஆ: 50,000 mixed values மேல `Shellwords.shellescape` (Ruby-ல 88 ms) **11.8x வேகமா** run ஆச்சு, மேலும் 20,000 strings மேல `slugify` (110 ms) **12.7x**.

விவரங்கள்: [ஆறு மொழிகள்](/docs/real-world/six-languages).
