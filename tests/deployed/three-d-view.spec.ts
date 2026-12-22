import { expect, test, type Page } from '@playwright/test'

// The 3D view's scene follows its inputs. The component publishes its Three.js objects on
// `window.__ressim`, so these tests read the mesh colours and well meshes the user sees drawn.

type SceneSummary = { cells: number; colours: string; distinctColours: number; background: string; wells: number }

type SceneObject = { type: string; children: SceneObject[]; geometry?: { type: string } }
type ExposedScene = {
  instancedMesh: { count: number; instanceColor: { array: Float32Array } } | null
  scene: SceneObject & { background: { getHexString(): string } }
}

function readScene(page: Page): Promise<SceneSummary> {
  return page.evaluate(() => {
    const { instancedMesh, scene } = (window as unknown as { __ressim: ExposedScene }).__ressim
    const array = instancedMesh?.instanceColor.array ?? new Float32Array()
    const cells: string[] = []
    for (let index = 0; index < array.length; index += 3) {
      cells.push(Array.from(array.slice(index, index + 3), (value) => value.toFixed(4)).join())
    }
    let wells = 0
    const visit = (object: SceneObject) => {
      if (object.geometry?.type === 'CylinderGeometry') wells += 1
      object.children.forEach(visit)
    }
    visit(scene)
    return {
      cells: instancedMesh?.count ?? 0,
      colours: cells.join(' '),
      distinctColours: new Set(cells).size,
      background: scene.background.getHexString(),
      wells,
    }
  })
}

/** Fraction of the legend canvas that is painted: a scalar bar fills it, the ternary triangle does not. */
function legendCoverage(page: Page): Promise<number> {
  return page.getByTestId('three-d-view-card').locator('.legend canvas').evaluate((element) => {
    const canvas = element as HTMLCanvasElement
    const { data } = canvas.getContext('2d')!.getImageData(0, 0, canvas.width, canvas.height)
    let painted = 0
    for (let index = 3; index < data.length; index += 4) if (data[index] > 0) painted += 1
    return painted / (canvas.width * canvas.height)
  })
}

async function runSingleCase(page: Page): Promise<string[]> {
  const errors: string[] = []
  page.on('pageerror', (error) => errors.push(error.message))
  page.on('console', (message) => {
    if (message.type() === 'error') errors.push(message.text())
  })
  await page.goto('./', { waitUntil: 'networkidle' })
  await page.getByTestId('scenario-gas_injection').click()
  const variants = page.locator('[data-testid^="variant-"]')
  for (let index = 1; index < await variants.count(); index += 1) {
    const variant = variants.nth(index)
    if (await variant.getAttribute('aria-pressed') === 'true') await variant.click()
  }
  await page.getByRole('button', { name: /^Run \d/ }).click()
  await expect(page.getByTestId('run-status')).toHaveText('Complete', { timeout: 300_000 })
  return errors
}

test('the 3D scene follows the replay slider, property, legend range and theme', async ({ page }) => {
  const errors = await runSingleCase(page)
  const card = page.getByTestId('three-d-view-card')
  const slider = card.locator('input.time-slider')
  const [min, max] = [card.locator('input[type="number"]').nth(0), card.locator('input[type="number"]').nth(1)]
  const pick = (name: string) => card.getByRole('button', { name, exact: true }).click()
  const colours = async () => (await readScene(page)).colours

  // The run is coloured by the scenario's declared property, with its wells drawn.
  await expect.poll(async () => (await readScene(page)).distinctColours).toBeGreaterThan(1)
  const final = await readScene(page)
  expect(final.cells).toBeGreaterThan(0)
  expect(final.wells).toBeGreaterThan(0)
  expect(await legendCoverage(page)).toBe(1)

  // Replay: an early step differs, and returning to the last one restores it.
  const last = await slider.getAttribute('max')
  await slider.fill('0')
  await expect.poll(colours).not.toBe(final.colours)
  expect((await readScene(page)).wells).toBe(final.wells)
  await slider.fill(last!)
  await expect.poll(colours).toBe(final.colours)

  // Legend range: a manual bound recolours, an inverted range is put in order, Auto restores.
  const [autoMin, autoMax] = [await min.inputValue(), await max.inputValue()]
  await max.fill('0.3')
  await expect.poll(colours).not.toBe(final.colours)
  await min.fill('0.6')
  await expect(min).toHaveValue('0.3')
  await expect(max).toHaveValue('0.6')
  await card.getByRole('button', { name: 'Auto', exact: true }).nth(0).click()
  await card.getByRole('button', { name: 'Auto', exact: true }).nth(1).click()
  await expect(min).toHaveValue(autoMin)
  await expect(max).toHaveValue(autoMax)
  await expect.poll(colours).toBe(final.colours)

  // Property: pressure recolours with its own range; ternary swaps in the triangular legend, which
  // is drawn after its canvas is resized; the scalar bar comes back afterwards.
  await pick('Pressure')
  await expect.poll(colours).not.toBe(final.colours)
  await expect(max).not.toHaveValue(autoMax)
  const pressureColours = await colours()
  await pick('Ternary Sat')
  await expect.poll(colours).not.toBe(pressureColours)
  await expect(min).toHaveCount(0)
  await expect.poll(() => legendCoverage(page)).toBeGreaterThan(0.2)
  expect(await legendCoverage(page)).toBeLessThan(0.6)
  await pick('Pressure')
  await expect.poll(colours).toBe(pressureColours)
  await expect.poll(() => legendCoverage(page)).toBe(1)

  // Tooltip: the cell under the pointer, gone when the pointer is off the model.
  const canvas = card.locator('.viz canvas')
  await canvas.scrollIntoViewIfNeeded()
  const box = (await canvas.boundingBox())!
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
  await expect(card.getByText(/Cell: i=\d+, j=\d+, k=\d+/)).toBeVisible()
  await page.mouse.move(box.x + 3, box.y + 3)
  await expect(card.getByText(/Cell: i=/)).toHaveCount(0)

  // Theme: only the background changes.
  await page.getByRole('button', { name: /theme|dark|light/i }).first().click()
  await expect.poll(async () => (await readScene(page)).background).not.toBe(final.background)
  expect(await colours()).toBe(pressureColours)

  expect(errors).toEqual([])
})
