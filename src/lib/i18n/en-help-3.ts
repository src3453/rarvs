// 英語のヘルプ (3/3): 受像機クロック・テープのフォーマット・出力・DV・キャプチャ・音声
export const help3: Record<string, string> = {
  "decoder.clocks.chroma.offset_ppm":
    "Free-running frequency offset of the receiver's color subcarrier oscillator (crystal VCXO). With PLL response below 1 a steady phase error remains: NTSC shows an overall hue shift (the kind fixed with the tint control), PAL shows reduced saturation. 0 is an ideal oscillator. 14 ppm ≈ 50 Hz (NTSC).",
  "decoder.clocks.chroma.drift_ppm": "Slow, random frequency change of the subcarrier oscillator from temperature and so on (rms). With finite PLL response the hue wanders slowly.",
  "decoder.clocks.chroma.wow_ppm": "Slow periodic frequency wobble of the subcarrier oscillator; hue drifts back and forth.",
  "decoder.clocks.chroma.wow_hz": "Subcarrier wow period. 0.1 Hz cycles hue about every 10 seconds.",
  "decoder.clocks.chroma.flutter_hz": "Subcarrier flutter period. Near mains ripple (50/60 Hz and harmonics) it becomes horizontal hue bands.",
  "decoder.clocks.chroma.flutter_ppm": "Fast periodic frequency wobble of the subcarrier oscillator (mains ripple, vibration). Hue jitters finely; at some frequencies it becomes horizontal bands.",
  "decoder.clocks.chroma.jitter_ns": "Line-by-line wobble of the subcarrier reference phase (rms). 1 ns ≈ 1.3° (NTSC), giving line-level hue grain.",
  "decoder.clocks.horizontal.offset_ppm":
    "Free-running frequency offset of the horizontal oscillator. With finite AFC response the whole picture shifts horizontally (≈ offset × 1 line × (1 − response) / response); beyond pull-in range it loses sync and tears diagonally.",
  "decoder.clocks.horizontal.drift_ppm": "Slow random frequency change of the horizontal oscillator (rms); horizontal position wanders slowly.",
  "decoder.clocks.horizontal.wow_ppm": "Slow periodic frequency wobble of the horizontal oscillator; the picture sways left and right.",
  "decoder.clocks.horizontal.wow_hz": "Horizontal wow period. 0.1 Hz sways the picture once each way about every 10 seconds.",
  "decoder.clocks.horizontal.flutter_hz": "Horizontal flutter period. Near mains ripple, vertical lines ripple finely.",
  "decoder.clocks.horizontal.flutter_ppm": "Fast periodic frequency wobble of the horizontal oscillator (mains ripple etc.); vertical lines ripple.",
  "decoder.clocks.horizontal.jitter_ns": "Line-by-line timing wobble of the horizontal oscillator (rms). 1 sample ≈ 70 ns (NTSC), making vertical edges jagged.",
  "decoder.clocks.vertical.offset_ppm":
    "Vertical oscillator frequency offset (added to the vertical-hold free-running period). Inside the sync window it pulls in; outside, the picture rolls vertically.",
  "decoder.clocks.vertical.drift_ppm": "Slow random frequency change of the vertical oscillator (rms). Near the window edge it occasionally loses sync and rolls.",
  "decoder.clocks.vertical.wow_ppm": "Slow periodic frequency wobble of the vertical oscillator.",
  "decoder.clocks.vertical.wow_hz": "Vertical wow period; changes how fast the picture rolls when out of sync.",
  "decoder.clocks.vertical.flutter_hz": "Vertical flutter period; while free-running the picture trembles vertically.",
  "decoder.clocks.vertical.flutter_ppm": "Fast periodic frequency wobble of the vertical oscillator.",
  "decoder.clocks.vertical.jitter_ns": "Trigger-time wobble while the vertical oscillator free-runs (rms). 1 line ≈ 63.6 µs. Makes the rolling picture tremble vertically.",
  "decoder.clocks.chroma.drift_time_s": "Drift correlation time; over longer times it moves to another frequency.",
  "decoder.clocks.horizontal.drift_time_s": "Drift correlation time; over longer times it moves to another frequency.",
  "decoder.clocks.vertical.drift_time_s": "Drift correlation time; over longer times it moves to another frequency.",
  "decoder.pal_delay_line": "PAL's 1H delay line (PAL-D). Off gives simple PAL, where phase error appears as alternating-line hue shift (Hanover bars).",
  "tape.format":
    "Tape format. VHS / Beta / Video8 share the same scheme (FM luma + color-under chroma) with different carrier frequencies and bandwidths. S-VHS / Hi8 raise the carrier and widen luma bandwidth for higher quality, usually connected over S-Video. Hi8 XR drops the filter that avoids the FM audio band, for about 10% more detail. VHS-C / S-VHS-C are compact cassettes with the picture quality of VHS / S-VHS; four heads on a small drum record them, so the pattern of sideways timing error repeats every four fields. DV (MiniDV) / Digital8 are digital and use the “DV” settings instead of analog tape processing. Betacam (oxide tape) / Betacam SP (metal tape) are broadcast formats that record luma and color difference on separate tracks; the cassette looks similar but is not compatible with Beta. U-matic (3/4 inch) is a professional color-under format with a faster head and less noise than home formats; SP raises the carrier for higher quality. 1-inch (Type C) is the broadcast editing format and records the composite signal as it is.",
  "tape.luma_model":
    "Compute FM: frequency-modulates luma, passes the head/tape channel and noise, and demodulates with the selected detector. Bearding, snow and RF-level drops emerge naturally (heavy). Simple: approximates with bandwidth limiting and added noise (light).",
  "tape.fm_sync_mhz": "Carrier frequency recording the sync tip. VHS 3.4 MHz, Hi8 5.7 MHz and so on.",
  "tape.fm_white_mhz": "Carrier frequency recording white peak. The difference from sync tip is the deviation.",
  "tape.fm_channel_mhz":
    "Playback channel (head, tape, playback amp) bandwidth. Narrow weakens the carrier at white edges; zero crossings are missed and a black streak appears to the right of white (bearding). A proxy for head wear.",
  "tape.fm_demod":
    "How the played-back FM is turned back into luma. Ordinary pictures differ little; weak RF shows the difference. Zero crossing: times the interval between crossings; slightly soft with less noise, but weak RF gives sharp, fully driven specks. Delay line: multiplies the limited signal by a delayed copy. Hilbert transform: measures the phase advance directly; these two look nearly the same. PLL: an oscillator follows the carrier; the most detail, but also the most noise.",
  "tape.writing_speed_mps":
    "Relative video-head-to-tape speed. Determined by format and TV system (VHS NTSC ≈ 5.8 m/s, PAL ≈ 4.85, Beta and Betacam ≈ 6.9 / 5.8, 8mm ≈ 3.75 / 3.1). Recording wavelength is speed / frequency, so slower formats lose more to the same contamination.",
  "tape.head_loss_um":
    "The part of the head-to-tape loss that the deck's playback EQ restores. The signal comes back flat, but noise is lifted with it, so brighter areas get noisier. 0.27 is the average measured on two commercial VHS tapes.",
  "tape.head_spacing_um":
    "Extra head-to-tape spacing the playback EQ does not expect (head dirt, tape lift, wear). Loss is 54.6 × spacing / wavelength [dB], falling much more for the high white carrier (VHS 0.5 µm ≈ 21 dB at white). Noise does not drop, so S/N falls and whites show noise/snow first. Color-under noise also rises slightly.",
  "tape.fm_noise": "Playback RF noise (relative to carrier). Higher adds black-and-white grain and degrades sharply with tracking error. On VHS, 0.022 matches one measured commercial SP tape.",
  "tape.color_under_khz": "Color-under chroma frequency. VHS 629 kHz, Beta 688 kHz, 8mm 743 kHz (NTSC).",
  "tape.color_under_level": "Color-under chroma recording level (relative to the FM carrier). Higher puts moiré on luma in saturated colors.",
  "output.connection":
    "Player-to-receiver connection. Without tape, the source is connected directly to the receiver. S-Video sends Y and C separately, avoiding the receiver's Y/C separation dot crawl and cross-color. Component demodulates color in the deck and sends Y and color difference (Pb = B-Y, Pr = R-Y); the receiver's subcarrier sync is bypassed, so hue wobble, ACC, color killer and hue control do not apply. Direct (digital / HDMI) samples in the deck and sends digital, bypassing receiver sharpening, gamma and oscillator wobble (it does not carry captions/teletext). DV, Betacam and paths without tape send the picture as-is in digital form. It becomes composite when the receiver is fed over RF (including any RF use without tape) and with 1-inch Type C.",
  "betacam.c_fm_low_mhz": "Low end of the chroma track's carrier (negative color-difference peak). Betacam 4.0 MHz, SP 5.6 MHz.",
  "betacam.c_fm_high_mhz": "High end of the chroma track's carrier (positive color-difference peak). Betacam 5.7 MHz, SP 7.3 MHz; lower than the luma track.",
  "betacam.tbc":
    "Measures sync on both tracks and corrects their timing. Without it, color, which was compressed to half duration, wobbles twice as far as luma once expanded and spills over edges. The “TBC” group (an external TBC) is not used.",
  "betacam.tbc_range_us": "Largest timing error the built-in TBC can correct. Transport wobble or search skew beyond this remains.",
  "betacam.head_jitter_ns": "How far the luma and chroma heads wobble independently (rms). With the TBC off, luma and color positions vary line by line.",
  "betacam.track_skew_ns": "Time difference between reading the two tracks. With the TBC off, color shifts from luma by twice this amount.",
  "betacam.gain_mismatch_pct": "Record-side level error of B-Y relative to R-Y. Anything but 0 changes hue and saturation.",
  "betacam.show_ctdm": "Shows the chroma track before expansion, in black and white. From the left: sync, R-Y (first half), B-Y (second half), each a picture squeezed to half width.",
  "type_c.tbc": "The player's TBC. Corrects timing from horizontal sync and the color burst. With it off, the picture wobbles sideways and hue breaks up line by line.",
  "type_c.tbc_range_us": "Largest timing error the TBC can correct. Transport wobble or search skew beyond this remains.",
  "type_c.velocity_comp": "Also corrects timing that changes within a line. With it off, the TBC only aligns the start of each line, so hue scatters more and more toward the right and shows as horizontal color banding. The size of the error follows the transport jitter.",
  "type_c.residual_ns": "Wobble the TBC leaves behind (rms). 1 ns shifts hue by about 1.3° (1.6° in PAL).",
  "type_c.sync_head": "The tape wraps only 346° of the drum, so the video head cannot record about 10 lines of the vertical interval. When on, a separate head records them. When off, only sync is rebuilt and any VBI data there is lost.",
  "output.direct_sampling": "Direct-connection chroma sampling. 4:2:2 halves horizontal chroma resolution, smearing fine vertical color stripes.",
  "output.screen_aspect":
    "Final display aspect. Native path uses 4:3 for VHS / NTSC, VCD and LD, 16:9 for MUSE / W-VHS, and the DVD disc aspect (4:3 / 16:9) for DVD-Video. Choosing 4:3 or 16:9 converts to a square-pixel frame of that aspect. 16:9 stretches a 4:3 picture horizontally (anamorphic); 4:3 narrows a 16:9 picture back to 4:3.",
  "output.aspect_mode":
    "Stretch: fill the whole target aspect by scaling horizontally (or vertically), like an anamorphic recording on a 16:9 TV. Keep aspect: preserve the source shape and fill the remainder with bars (letterbox for 16:9 on 4:3, pillarbox for 4:3 on 16:9). Crop: preserve the source shape, fill the screen and discard the overflow (the sides for 16:9 to 4:3, the top and bottom for 4:3 to 16:9).",
  "output.bars.fill": "How the bars from the final screen conversion are painted: a solid color, or the same picture enlarged to fill the screen and blurred. These bars do not go through the tape or receiver, so they stay clean.",
  "output.bars.color": "Color of solid bars.",
  "output.bars.blur_pct": "Spread of the blur (standard deviation) as a share of the screen height.",
  "output.bars.brightness": "Brightness of the blurred bars. 1 matches the picture; lower values darken the bars so the picture stands out.",
  "output.bars.saturation": "Saturation of the blurred bars. 0 is black and white, 1 matches the picture.",
  "output.bars.hue_deg": "Hue rotation of the blurred bars.",
  "output.bars.color_temp": "Color temperature of the blurred bars. Negative is bluer, positive is redder.",
  "source.bars.fill": "How the bars around a camera, video or still image are painted: a solid color, or the same picture enlarged to fill the screen and blurred. These bars go through the tape and receiver as part of the picture.",
  "source.bars.color": "Color of solid bars.",
  "source.bars.blur_pct": "Spread of the blur (standard deviation) as a share of the screen height.",
  "source.bars.brightness": "Brightness of the blurred bars. 1 matches the picture; lower values darken the bars so the picture stands out.",
  "source.bars.saturation": "Saturation of the blurred bars. 0 is black and white, 1 matches the picture.",
  "source.bars.hue_deg": "Hue rotation of the blurred bars.",
  "source.bars.color_temp": "Color temperature of the blurred bars. Negative is bluer, positive is redder.",
  "output.deinterlace":
    "Weave interleaves with the previous field. Bob duplicates the current field's lines. Single field line-doubles only one of the two fields (half vertical resolution, about 30fps, no vertical bobbing). Blending averages adjacent lines. Motion-adaptive Blending weaves still areas and averages moving ones. Yadif (Yadifmod2) is a native implementation using per-field still detection and edge-directed interpolation. QTGMC is an unfinished lightweight prototype: only block motion compensation and edge-directed interpolation; the full QTGMC pipeline, high-precision multi-stage motion estimation, temporal denoising and source matching are not implemented.",
  "output.deinterlace_params.weave_temporal_weight_pct":
    "Weight of the previous field. 100% is normal Weave. Lower mixes in spatial interpolation from the current field, weakening combing.",
  "output.deinterlace_params.bob_blend_pct":
    "How far Bob's missing lines move from nearest-neighbor to the average of the lines above and below. 0% duplicates, 100% linearly interpolates.",
  "output.deinterlace_params.single_field_parity":
    "Which field Single field shows. Even is the field on even-numbered lines (counting from 0), Odd the one on odd lines.",
  "output.deinterlace_params.blend_strength_pct":
    "Blending interpolation amount. 0% is nearest-neighbor like Bob; 100% averages adjacent current-field lines.",
  "output.deinterlace_params.motion_adaptive_threshold":
    "Difference from the field two frames back above which a pixel counts as moving. Smaller increases motion detection and reduces trails but adds spatial interpolation.",
  "output.deinterlace_params.motion_adaptive_blend_pct":
    "Spatial interpolation amount in areas judged moving. 0% nearest-neighbor, 100% average of lines above and below. Still areas use the previous field.",
  "output.deinterlace_params.yadif_motion_threshold":
    "Difference from the field two frames back at or below this is treated as still. Smaller suppresses temporal trails; larger uses the previous field over more area.",
  "output.deinterlace_params.yadif_search_radius":
    "Horizontal range searched in the lines above and below to fill a missing line. Larger follows diagonal edges better.",
  "output.deinterlace_params.yadif_temporal_weight_pct":
    "Previous-field blend in areas judged still. 0% spatial only, 100% uses the previous field as-is.",
  "output.deinterlace_params.qtgmc_block_size":
    "Block width for QTGMC-style motion estimation; height is half the width. Larger suits smooth regions, smaller follows local motion better.",
  "output.deinterlace_params.qtgmc_search_radius":
    "Search range for block motion estimation. Horizontal is in pixels, vertical in field lines. Larger tracks bigger motion but costs more.",
  "output.deinterlace_params.qtgmc_temporal_weight_pct":
    "Blend of the motion-compensated previous field. Lower reduces temporal trails; higher reduces flicker and noise in still areas.",
  "output.deinterlace_params.qtgmc_sharpness_pct":
    "Edge enhancement added after edge-directed interpolation. Higher brings out detail but also ringing and noise.",
  "encoder.enabled":
    "Off skips generating the NTSC / PAL signal and passes video digitally. For trying just the camera tube, OSD, DV or capture. With DV it gives the same path as FireWire (i.LINK) capture.",
  "dv.bitrate_scale":
    "Multiplier for the bit budget of one segment (5 macroblocks). 1 is the standard 25 Mbps. Lower makes block and mosquito noise stand out in detailed or noisy areas.",
  "dv.dct_248":
    "For blocks where the top and bottom lines (different fields) disagree strongly, transforms into field sums and differences. Off encodes moving areas as 8×8 with interlaced combing and looks coarser.",
  "dv.noise_rate":
    "Frequency of burst noise corrupting tape data. Byte errors hit macroblocks consecutive in read order. What ECC cannot correct is concealed, or missed and decoded corrupted (stripes, grids, color-shifted blocks).",
  "dv.noise_length": "Mean length of one burst (number of macroblocks). It runs left to right along a 48-line band and continues into the next band when long.",
  "dv.noise_density":
    "Probability that a byte is corrupted within a burst. ECC corrects up to 4 bytes per macroblock (77 bytes).",
  "dv.ecc": "Error correction (inner Reed–Solomon). Off decodes every error corrupted (like playing a broken file).",
  "dv.ecc_miss": "Probability of missing an uncorrectable error, which gives blocks with wrong brightness or color. Detected errors are filled from the previous frame, but detailed blocks that kept overflow data there pick up stripes or checkerboards.",
  "dv.concealment":
    "Fills unreadable blocks from the same position in the previous frame. On moving video this leaves mosaic-like trails. Off shows corrupted blocks in random colors.",
  "dv.error_rate": "Probability of a read error per macroblock (detected and concealed) [1/frame].",
  "dv.burst_rate": "Frequency of unreadable spans (dropouts) from tape scratches and so on.",
  "dv.burst_length": "Mean length of one dropout [5 macroblocks]. 27 is one whole track (one 48-line band of the picture).",
  "dv.head_clog_rate":
    "Head clogs. One head freezes every other track (blocks scattered across the picture); both freeze the whole frame on the previous one.",
  "dv.head_clog_frames": "Mean length of one clog [frames]. Longer makes concealment trails last longer.",
  "dv.edge_loss":
    "Average share of each track that cannot be read at its ends, from a dirty or misaligned head. The left edge of the picture breaks up widely and the right edge narrowly, by a different width in each band. Most visible while the camera pans.",
  "capture.enabled": "Models capturing the received picture with a capture device, digitized and compressed.",
  "capture.levels": "Video-range (16-235) vs full-range handling. Getting it wrong raises and dulls blacks (raised black) or crushes blacks and clips whites.",
  "capture.chroma_subsampling": "Chroma subsampling. 4:2:0 loses resolution both ways; 4:1:1 mostly horizontally.",
  "capture.adc_bits": "ADC quantization bits. Fewer adds banding to gradients.",
  "capture.codec": "Compresses the captured video. When the bitrate is too low, each codec breaks up in its own way.",
  "capture.codec_type":
    "Compression codec. MPEG-2 shows 8×8 block and mosquito noise. Motion JPEG compresses every picture on its own, so motion does not break it up, but it needs several times the bitrate and turns into tiles when starved (aim for 5000 kbps or more). H.264 / VP9 / AV1 smooth over block borders, so noise and fine texture vanish into a painted-over blur instead. The later ones use larger blocks and finer prediction. They take more processing, AV1 the most.",
  "capture.bitrate_kbps": "Target bitrate (normalized to 29.97 fps). Lower increases block noise.",
  "capture.gop": "I-frame interval. Long GOPs make quality pulse periodically at I-frames. Not used by Motion JPEG.",
  "capture.motion_search": "Motion-compensation search range. 0 disables motion compensation (moving parts break up easily). Not used by Motion JPEG.",
  "capture.rate_control": "Rate-control response. Higher makes quality “breathe” per scene.",
  "capture.frame_drop_rate": "Probability of a dropped frame (repeating the previous one).",
  "audio.enabled": "Applies degradation to the audio track when playing video files and on export.",
  "audio.video_sync":
    "Video and audio are recorded on the same tape, so tape defects hit both at the same moment. When on, the video's tracking error, creases, dropouts, wow and head switching also show up in the audio " +
    "(Hi-Fi loses carrier and gets noisy as the noise bar passes; linear goes dull on creases and dropouts). The audio-only dropout rate is not used. Off when the video does not go through tape, and for digital audio.",
  "audio.rf_sync":
    "When the video goes through RF (broadcast reception or RF connection), add FM sound noise from the same reception state as the snow. Hiss rises with the snow amount and the signal level (including flutter when AGC is on). " +
    "When C/N falls below the FM threshold (very heavy snow), crackling clicks appear. Broadcast noise is recorded onto the tape; RF-connection noise is added at the TV end.",
  "audio.mode":
    "Linear: fixed-head normal audio. The two sides are separate tracks; narrowband, with hiss and wow/flutter.\nHi-Fi: rotating-head FM audio. Actual 1.3/1.7 MHz (NTSC) and 1.4/1.8 MHz (PAL) carriers are generated, passed through RF noise and carrier loss, then demodulated with I/Q phase detection. Stereo and wideband, but with head-switch buzz.",
  "audio.low_cut_hz": "Linear-track low cutoff. Higher thins the bass.",
  "audio.high_cut_hz": "Linear-track record/playback amp high cutoff. Tape speed and head losses apply separately.",
  "audio.tape_speed":
    "Linear-track tape speed (relative to SP: standard 1, 3× mode (EP) 0.333, LP 0.5). SP is 33.35 mm/s (NTSC), 23.39 mm/s (PAL). Playback EQ stays set for SP, so slower speeds shorten wavelength and make spacing and gap losses muffle the highs.",
  "audio.head_gap_um": "Audio head gap length. Output vanishes when wavelength equals the gap (speed / gap; ≈ 11 kHz at 3× mode with 1 µm). No effect at SP standard.",
  "audio.head_spacing_um": "Extra audio head-to-tape spacing (head dirt, tape wear); highs fall exponentially.",
  "audio.drive_db": "Recording level. Higher distorts through tape saturation.",
  "audio.hiss_db": "Amount of linear-track tape hiss. The color changes its spectrum (pink is 1/f, brown 1/f²). Hi-Fi uses FM RF noise instead.",
  "audio.hiss_color":
    "Spectrum of the hiss. White is flat (hiss), pink is 1/f (tape-like), brown is 1/f² (rumble-heavy). Used on the linear track; Hi-Fi FM demodulation noise is inherently triangular (rising with frequency) and its level is set by FM RF noise.",
  "audio.warmth":
    "Tape warmth: asymmetric saturation adds even and odd harmonics and rounds off hard, digital-sounding audio. Higher values fatten the lows and soften the highs (like the saturation in ChowTapeModel).",
  "audio.wow_pct": "Pitch wobble from slow speed variation.",
  "audio.flutter_pct": "Roughness and tremble from fast speed variation.",
  "audio.dropout_rate": "Frequency of dropouts where sound briefly muffles and thins (per second).",
  "audio.bias_level":
    "AC bias field for the linear track (multiple of coercivity Hc, when the magnetic model is J-A). Around 2 records almost linearly. Too little distorts quiet sounds in a dead zone (crossover distortion) and compresses loud ones early; too much loses sensitivity (compensated by recording level).",
  "audio.hifi_buzz": "Amount of Hi-Fi head-switch buzz; increases with tracking error.",
  "audio.hifi_rf_noise_db": "RF noise added to the Hi-Fi FM carriers. With the compander off, the demodulated hiss RMS approximately matches this value. Lower gives a cleaner signal; higher triggers FM threshold effects and eventually breaks demodulation.",
  "audio.hifi_preemphasis_us": "Hi-Fi FM pre-emphasis time constant. Highs are boosted on record and cut by the same curve on playback; larger values reduce the boost.",
  "audio.hifi_deviation_khz": "Hi-Fi FM deviation. Smaller values clip loud passages sooner (deviation limit); larger values leave more headroom.",
  "audio.hifi_compand": "Strength of the Hi-Fi 2:1 compander (compress on record, expand on playback). Suppresses noise in quiet passages but can pump on transients when high.",
  "audio.hum_db": "Amount of mains hum (ground-loop boom).",
  "audio.hum_hz": "Mains frequency: 50 Hz in eastern Japan, 60 Hz in western Japan and North America.",
  "audio.agc": "Strength of automatic recording level. Causes volume pumping and noise rising in silence.",
  "audio.sample_rate_hz": "Capture ADC sampling rate. Lower muffles highs.",
  "audio.bits": "Capture ADC quantization bits. Fewer increases quantization noise.",
  "audio.mono": "Sum audio to mono.",
  "audio.digital_adpcm_bits": "Bits per IMA ADPCM sample. 4 is standard; 3 is coarser and grittier.",
  "audio.digital_adpcm": "Compress and decode with IMA ADPCM (4 bits per sample), applied after the ADC sampling rate and bit depth. Adds coarse, grainy quantization noise that is worse on loud sounds; combine with a low sampling rate for a phone or game-console sound.",
  "audio.digital_error_rate": "How often uncorrectable errors hit digital audio (per second). Digital audio does not degrade gradually: it is perfectly clean until an error happens, then breaks suddenly.",
  "audio.digital_burst_ms": "Mean duration of one error. Errors start and end on audio-frame boundaries.",
  "audio.digital_frame_ms": "Audio frame length that errors align to. DVD AC-3 is 32 ms; DV is about 33 ms.",
  "audio.digital_mute": "How likely an error is a mute: the frame is dropped, the sound skips, and a click appears at the edges.",
  "audio.digital_repeat": "How likely an error is a repeat: the previous frame or a short fragment loops (stutter).",
  "audio.digital_noise": "How likely an error is decode noise: a failed codeword is decoded anyway, giving crackling, buzzing bursts.",
  "audio.codec_kbps": "AAC bitrate on export. Lower increases compression noise.",
};
