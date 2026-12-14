/** Forme des traductions d'une autre langue : les mêmes clés que le français, ni plus ni moins. */
export type Messages<T> = { [K in keyof T]: T[K] extends string ? string : Messages<T[K]> }
