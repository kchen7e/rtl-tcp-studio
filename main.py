import subprocess
import numpy as np

bands = [
    ("Local FM (90.9 MHz)", 90.9e6),
    ("Airband Voice (124.7 MHz)", 124.7e6),
    ("UHF CB Ch 1 (476.425 MHz)", 476.425e6),
    ("Aircraft ADS-B (1090 MHz)", 1090.0e6),
]

num_bytes = 262144  # 131,072 I/Q sample pairs

for name, freq in bands:
  proc = subprocess.Popen(
      ["rtl_sdr", "-f", str(int(freq)), "-s", "1024000", "-g", "42", "-"],
      stdout=subprocess.PIPE,
      stderr=subprocess.DEVNULL,
  )
  try:
    raw = proc.stdout.read(num_bytes)
  finally:
    proc.terminate()
    proc.wait()

  iq = np.frombuffer(raw, dtype=np.uint8).astype(np.float32)
  iq = (iq - 127.5) / 127.5
  samples = iq[0::2] + 1j * iq[1::2]

  spectrum = np.fft.fftshift(np.fft.fft(samples))
  power_db = 10 * np.log10(np.mean(np.abs(spectrum) ** 2))
  peak_db = 10 * np.log10(np.max(np.abs(spectrum) ** 2))
  print(f"{name:28s} | Avg: {power_db:6.2f} dB | Peak: {peak_db:6.2f} dB")
