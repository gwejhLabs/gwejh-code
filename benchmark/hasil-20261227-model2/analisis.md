# Eksperimen model kedua — 2026-12-27

Model utama run penuh: Cloudflare Workers AI `@cf/meta/llama-3.3-70b-instruct-fp8-fast`
(config OpenCode provider `cloudflare`), temperature 0, protokol sama:
`trial.py plan/prompt/submit`, guide mini, maks 3 percobaan/sesi, usage API apa adanya.
Jeda 6,5 dtk antar-request untuk menghindari rate limit. Log: `runs.jsonl`,
mentah+usage_raw: `ringkasan-mentah.json`, jawaban per percobaan di folder ini.

## Hasil run penuh (8 tugas x gw/py, 28 percobaan terukur)

- gw: lulus akhir 5/8, lulus percobaan pertama 3/8, 18 percobaan.
  Input 6500, output 1553, total 8053 token.
- py: lulus akhir 8/8, lulus percobaan pertama 7/8, 10 percobaan.
  Input 1996, output 803, total 2799 token.
- Pasangan lulus bersama 5/8; median sesi pasangan itu gw 331 vs py 191 token
  (usage.py). Total sesi pasangan itu gw 3518 vs py 1009.
- Percobaan pertama saja (16 sesi): gw input 1927 output 598 total 2525;
  py input 1175 output 579 total 1754. Selisih input +752 (~94/tugas = guide mini),
  selisih output hanya +19.
- Reasoning: tidak ada. `reasoning_chars=0` di semua 28 percobaan, usage tanpa
  reasoning_tokens, output murni kode (raw content ~ ukuran kode). Jadi pada model
  non-reasoning ini output gw tidak membengkak; yang membuat gw mahal adalah
  (1) input guide tiap percobaan, (2) kegagalan+retry gw (5 sesi gw butuh >1
  percobaan, 3 gagal total: awal_inap, kode_antrean, ringkas_log; py hanya
  ringkas_log yang retry). Retry mengulang seluruh riwayat, input membengkak.

Per tugas (total sesi in/out/total, percobaan, lulus):
- jumlah_bus: gw 223/31/254 (1, lulus) vs py 129/54/183 (1, lulus)
- alarm_suhu: gw 239/92/331 (1, lulus) vs py 145/79/224 (1, lulus)
- boleh_masuk: gw 234/54/288 (1, lulus) vs py 140/51/191 (1, lulus)
- awal_inap: gw 1246/324/1570 (3, gagal) vs py 160/112/272 (1, lulus)
- nama_juara: gw 1035/171/1206 (3, lulus) vs py 147/29/176 (1, lulus)
- kode_antrean: gw 1107/200/1307 (3, gagal) vs py 152/53/205 (1, lulus)
- jarak_lift: gw 1153/286/1439 (3, lulus) vs py 154/81/235 (1, lulus)
- ringkas_log: gw 1263/395/1658 (3, gagal) vs py 969/344/1313 (3, lulus)

Kesimpulan model ini: Gwejh TIDAK lebih hemat total (8053 vs 2799, 2,88x),
bahkan percobaan pertama pun lebih mahal (2525 vs 1754, 1,44x) semata karena
guide. Output kode gw sebanding py (598 vs 579 percobaan pertama).

## Model lain yang dicoba sebelum run penuh (terputus, log terpisah)

- explabs `gpt-6-luna:free` -> `hasil-20261227-model2-luna-429/`:
  429 rate limit 10 req/menit setelah 9 sesi lulus percobaan pertama.
  4 pasangan lengkap: gw total 1816 (in 748 out 1068, reasoning_tokens 816 =
  76% output) vs py total 829 (in 372 out 457, reasoning_tokens 195).
  Output non-reasoning gw 252 vs py 262 (sebanding); selisih = reasoning + guide.
- zai-free `glm-4.7-flash` -> `hasil-20261227-model2-zai-429/`:
  429 overload di boleh_masuk gw percobaan 3. 2 pasangan lengkap:
  gw total 4545 (in 402 out 4143, reasoning_tokens 4004) vs py 2354
  (in 214 out 2140, reasoning_tokens 2007). Reasoning_content terpisah dan
  tersimpan sebagai *.reasoning.txt. Output non-reasoning 139 vs 133.
- cloudflare `@cf/openai/gpt-oss-20b` -> `hasil-20261227-model2-gptoss-cap256/`:
  output ke-cap 256 token, content kosong (habis di reasoning), gw 0/3 lulus.
  Dihentikan, tidak layak dibandingkan.
- nara `glm-5.3-flash-free`: 403 error 1010 dari VPS (blokir IP), tidak jalan.
- openrouter-free `z-ai/glm-5.3:free`: 429 upstream pada probe, tidak jalan.
- anoman `deepseek-v4-1-flash`: probe balas tapi usage menunjukkan cost
  (cost_idr 1), jadi tidak dipakai sebagai model gratis.

## Batas

- Satu run per model, temperature 0, 8 tugas kecil; bukan statistik kuat.
- Tokenizer tiap provider beda; perbandingan sah hanya gw-vs-py dalam model sama.
- Model kedua run penuh adalah non-reasoning dan lebih lemah di gw (5/8 lulus)
  daripada deepseek-flash eksperimen pertama (8/8); retry mendominasi total gw.
- Kesimpulan gabungan: di semua model yang terukur, gw lebih mahal total daripada
  py. Pada model reasoning selisihnya terutama reasoning_tokens untuk bahasa asing
  (luna/zai membuktikan eksplisit); pada model non-reasoning selisihnya guide
  input + retry. Kode gw sendiri tidak lebih panjang dari py.
