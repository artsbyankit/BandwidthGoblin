# Puts pet-beta/pet.css and pet.js into first.html between the PET-BETA markers.
import re, pathlib
here = pathlib.Path(__file__).parent
page = here.parent / 'first.html'
s = page.read_text()
css = (here / 'pet.css').read_text(); js = (here / 'pet.js').read_text().replace('</script', '<\\/script')
block = f'<!-- PET-BETA -->\n<style>{css}</style>\n<script>{js}</script>\n<!-- /PET-BETA -->'
s = re.sub(r'<link rel="stylesheet" href="pet-beta/pet.css">\n?', '', s)
s = re.sub(r'<script src="pet-beta/pet.js"></script>\n?', '', s)
if '<!-- PET-BETA -->' in s:
    s = re.sub(r'<!-- PET-BETA -->.*?<!-- /PET-BETA -->', lambda m: block, s, flags=re.S)
else:
    s = s.replace('</body>', block + '\n</body>', 1)
page.write_text(s)
