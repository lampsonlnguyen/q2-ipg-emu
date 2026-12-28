# Languages

The app shows the language Q2 Pod is set to (System settings → Language). It has no setting of its own. A language without a file here is shown in English.

- `<code>.tsv`: the translations. A first line `# <name>`, then `key<TAB>English<TAB>translation`.
- `texts.txt`: the English texts, the largest size of each, the width it must fit and in how many lines.
- `<code>.q2l`: both compiled with the letters they need. Only these go on the card.

To correct a translation, edit its `.tsv` and run `python3 tools/langpack.py build <code>` (Pillow with Raqm; arabic-reshaper and python-bidi for Arabic; the fonts named in the script). CI fails while a `.q2l` is out of date. The format is q2-2048's, with longer texts broken into lines.
