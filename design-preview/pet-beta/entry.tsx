// Beta: the app's own pet (src/renderer/src/components/hero/Pet.tsx) with cat ears, for
// design-preview/first.html. Rebuild with: npm run preview:pet  (see the command in README below)
import { createRoot } from 'react-dom/client'
import { useState } from 'react'
import { Pet, type PetSituation } from '../../src/renderer/src/components/hero/Pet'

function Demo(): React.JSX.Element {
  const [paused, setPaused] = useState(false)
  const situation: PetSituation = paused ? 'paused' : ''
  return (
    <div style={{ display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 10 }}>
      <Pet
        ears
        label={paused ? 'Resume all' : 'Pause all'}
        situation={situation}
        finishedCount={0}
        onPress={() => setPaused(!paused)}
      />
      <span>{paused ? 'Resume all' : 'Pause all'}</span>
    </div>
  )
}

for (const id of ['pet', 'pet-big']) {
  const el = document.getElementById(id)
  if (el) createRoot(el).render(<Demo />)
}
