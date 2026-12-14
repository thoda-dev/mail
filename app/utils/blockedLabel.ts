import { t } from '~/i18n'

/** Libellé du bandeau des contenus distants bloqués : images et fonds. */
export function blockedLabel(images: number, backgrounds: number) {
  const what = images && backgrounds
    ? t('reader.blocked.both', { images: t('reader.blocked.imagesCount', { n: images }, images), backgrounds: t('reader.blocked.backgroundsCount', { n: backgrounds }, backgrounds) })
    : images
      ? t('reader.blocked.images', { n: images }, images)
      : t('reader.blocked.backgrounds', { n: backgrounds }, backgrounds)
  return t('reader.blocked.label', { what })
}
