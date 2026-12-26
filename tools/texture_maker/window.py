"""The window, in a process of its own so that the terminal stays free:
shows the pictures named as `file=words` side by side, until its input ends or it is closed.
"""

import signal
import sys
import threading
import tkinter

from PIL import Image, ImageTk

TITLE = "atlas texture maker"


def main():
    signal.signal(signal.SIGINT, signal.SIG_IGN)  # the terminal's Ctrl-C is for the questions
    root = tkinter.Tk()
    root.title(TITLE)
    side = min((root.winfo_screenwidth() - 80) // max(len(sys.argv) - 1, 1), root.winfo_screenheight() - 200, 620)
    held = []
    for column, arg in enumerate(sys.argv[1:]):
        path, _, words = arg.partition("=")
        picture = Image.open(path)
        picture.thumbnail((side, side))
        held.append(ImageTk.PhotoImage(picture))
        tkinter.Label(root, image=held[-1]).grid(row=0, column=column, padx=8, pady=8)
        tkinter.Label(root, text=words).grid(row=1, column=column, pady=(0, 8))

    ended = threading.Event()
    threading.Thread(target=lambda: (sys.stdin.read(), ended.set()), daemon=True).start()

    def look():
        root.destroy() if ended.is_set() else root.after(100, look)

    look()
    root.update()
    root.lift()
    print("shown", flush=True)
    root.mainloop()


if __name__ == "__main__":
    main()
