package com.qwantarc.messenger.ui

import com.qwantarc.messenger.core.LinkSite

// The marks of the sites people share links to most, drawn simply in a 24 by
// 24 box, and the colours of the tiles they sit on. SiteMarks.swift has the
// same.

/** How a site is shown: its mark on a tile in its colour. */
internal class SiteMark(
    /** One colour, or a gradient from the bottom left to the top right. */
    val tile: List<Long>,
    val ink: Long,
    val shapes: List<ArtworkStroke>,
    /** Lines in the tile's colour, over the shapes. */
    val cuts: List<ArtworkStroke> = emptyList(),
)

internal val LinkSite.mark: SiteMark
    get() = marks[this] ?: globe

private val globe = SiteMark(
    tile = listOf(0xFFB9D3FF),
    ink = 0xFF141414,
    shapes = listOf(
        ArtworkStroke(StrokeKind.Stroke, "M19.6 12 C19.6 16.2 16.2 19.6 12 19.6 C7.8 19.6 4.4 16.2 4.4 12 C4.4 7.8 7.8 4.4 12 4.4 C16.2 4.4 19.6 7.8 19.6 12 Z", 1.6f, emptyList()),
        ArtworkStroke(StrokeKind.Stroke, "M15.3 12 C15.3 16.2 13.82 19.6 12 19.6 C10.18 19.6 8.7 16.2 8.7 12 C8.7 7.8 10.18 4.4 12 4.4 C13.82 4.4 15.3 7.8 15.3 12 Z", 1.6f, emptyList()),
        ArtworkStroke(StrokeKind.Stroke, "M4.7 9.6 L19.3 9.6", 1.6f, emptyList()),
        ArtworkStroke(StrokeKind.Stroke, "M4.7 14.4 L19.3 14.4", 1.6f, emptyList()),
    ),
)

private val marks: Map<LinkSite, SiteMark> by lazy {
    mapOf(
        LinkSite.YOU_TUBE to SiteMark(
            tile = listOf(0xFFFF0033),
            ink = 0xFFFFFFFF,
            shapes = listOf(
                ArtworkStroke(StrokeKind.Fill, "M9.4 7.4 L9.4 16.6 L17.2 12 Z", 1.4f, emptyList()),
            ),
        ),
        LinkSite.X to SiteMark(
            tile = listOf(0xFF000000),
            ink = 0xFFFFFFFF,
            shapes = listOf(
                ArtworkStroke(StrokeKind.Stroke, "M5.6 5.4 L15.4 18.6 L18.4 18.6 L8.6 5.4 Z", 1.5f, emptyList()),
                ArtworkStroke(StrokeKind.Stroke, "M18.2 5.4 L13.2 11.1", 1.7f, emptyList()),
                ArtworkStroke(StrokeKind.Stroke, "M5.8 18.6 L10.9 12.8", 1.7f, emptyList()),
            ),
        ),
        LinkSite.WHATS_APP to SiteMark(
            tile = listOf(0xFF25D366),
            ink = 0xFFFFFFFF,
            shapes = listOf(
                ArtworkStroke(StrokeKind.Stroke, "M4.6 19.4 L5.57 15.37 C3.85 12.14 4.75 8.13 7.7 5.95 C10.64 3.77 14.74 4.08 17.33 6.67 C19.92 9.26 20.23 13.36 18.05 16.3 C15.87 19.25 11.86 20.15 8.63 18.43 Z", 1.7f, emptyList()),
                ArtworkStroke(StrokeKind.Fill, "M9.5 8.2 C8.8 8.5 8.4 9.2 8.5 10 C8.8 12.7 11.3 15.2 14 15.6 C14.8 15.7 15.5 15.3 15.8 14.6 C16 14.2 15.9 13.9 15.5 13.7 L14.1 13 C13.8 12.8 13.5 12.9 13.3 13.1 L12.8 13.7 C11.8 13.2 10.9 12.3 10.4 11.3 L11 10.8 C11.2 10.6 11.3 10.3 11.2 10 L10.5 8.6 C10.3 8.2 9.9 8 9.5 8.2 Z", 0f, emptyList()),
            ),
        ),
        LinkSite.INSTAGRAM to SiteMark(
            tile = listOf(0xFFFDC04E, 0xFFE1306C, 0xFF7A3CC8),
            ink = 0xFFFFFFFF,
            shapes = listOf(
                ArtworkStroke(StrokeKind.Stroke, "M9.4 5.4 L14.6 5.4 C16.81 5.4 18.6 7.19 18.6 9.4 L18.6 14.6 C18.6 16.81 16.81 18.6 14.6 18.6 L9.4 18.6 C7.19 18.6 5.4 16.81 5.4 14.6 L5.4 9.4 C5.4 7.19 7.19 5.4 9.4 5.4 Z", 1.7f, emptyList()),
                ArtworkStroke(StrokeKind.Stroke, "M15.1 12 C15.1 13.71 13.71 15.1 12 15.1 C10.29 15.1 8.9 13.71 8.9 12 C8.9 10.29 10.29 8.9 12 8.9 C13.71 8.9 15.1 10.29 15.1 12 Z", 1.7f, emptyList()),
                ArtworkStroke(StrokeKind.Fill, "M16.85 8.1 C16.85 8.62 16.42 9.05 15.9 9.05 C15.38 9.05 14.95 8.62 14.95 8.1 C14.95 7.58 15.38 7.15 15.9 7.15 C16.42 7.15 16.85 7.58 16.85 8.1 Z", 0f, emptyList()),
            ),
        ),
        LinkSite.FACEBOOK to SiteMark(
            tile = listOf(0xFF1877F2),
            ink = 0xFFFFFFFF,
            shapes = listOf(
                ArtworkStroke(StrokeKind.Fill, "M13.7 20.2 L13.7 13.3 L16.1 13.3 L16.5 10.5 L13.7 10.5 L13.7 8.8 C13.7 7.9 14.1 7.3 15.2 7.3 L16.6 7.3 L16.6 4.8 C16.2 4.7 15.4 4.6 14.5 4.6 C12.3 4.6 10.9 5.9 10.9 8.3 L10.9 10.5 L8.4 10.5 L8.4 13.3 L10.9 13.3 L10.9 20.2 Z", 0f, emptyList()),
            ),
        ),
        LinkSite.TIK_TOK to SiteMark(
            tile = listOf(0xFF000000),
            ink = 0xFFFFFFFF,
            shapes = listOf(
                ArtworkStroke(StrokeKind.Fill, "M12.9 4.4 L15.5 4.4 C15.7 6.5 16.9 7.8 18.9 8 L18.9 10.6 C17.6 10.6 16.5 10.2 15.5 9.5 L15.5 14.8 C15.5 17.7 13.4 19.7 10.7 19.7 C8.1 19.7 6 17.6 6 15 C6 12.2 8.3 10.1 11.1 10.4 L11.1 13 C9.7 12.7 8.6 13.7 8.6 15 C8.6 16.2 9.5 17.1 10.7 17.1 C12 17.1 12.9 16.2 12.9 14.7 Z", 0f, emptyList()),
            ),
        ),
        LinkSite.SPOTIFY to SiteMark(
            tile = listOf(0xFF1ED760),
            ink = 0xFF141414,
            shapes = listOf(
                ArtworkStroke(StrokeKind.Stroke, "M6 9.2 C10 8 14.6 8.4 18.1 10.4", 2f, emptyList()),
                ArtworkStroke(StrokeKind.Stroke, "M6.7 12.6 C10.1 11.6 13.8 12 16.8 13.7", 1.8f, emptyList()),
                ArtworkStroke(StrokeKind.Stroke, "M7.4 15.8 C10.2 15 13 15.3 15.5 16.7", 1.6f, emptyList()),
            ),
        ),
        LinkSite.GIT_HUB to SiteMark(
            tile = listOf(0xFF24292F),
            ink = 0xFFFFFFFF,
            shapes = listOf(
                ArtworkStroke(StrokeKind.Fill, "M9.7 19.6 L9.7 17.2 C6.9 16.9 5 15.2 5 11.9 C5 10.6 5.4 9.6 6.2 8.8 C6 7.7 6.1 6.5 6.5 5.5 C7.7 5.5 8.9 6.1 9.8 6.8 C11.2 6.4 12.8 6.4 14.2 6.8 C15.1 6.1 16.3 5.5 17.5 5.5 C17.9 6.5 18 7.7 17.8 8.8 C18.6 9.6 19 10.6 19 11.9 C19 15.2 17.1 16.9 14.3 17.2 L14.3 19.6 Z", 0.8f, emptyList()),
                ArtworkStroke(StrokeKind.Stroke, "M9.4 18.2 C7.2 18.6 6.7 16.9 5.4 16.6", 1.3f, emptyList()),
            ),
        ),
        LinkSite.REDDIT to SiteMark(
            tile = listOf(0xFFFF4500),
            ink = 0xFFFFFFFF,
            shapes = listOf(
                ArtworkStroke(StrokeKind.Fill, "M19 13.6 C19 16.25 15.87 18.4 12 18.4 C8.13 18.4 5 16.25 5 13.6 C5 10.95 8.13 8.8 12 8.8 C15.87 8.8 19 10.95 19 13.6 Z", 0f, emptyList()),
                ArtworkStroke(StrokeKind.Fill, "M7.1 11.3 C7.1 12.24 6.34 13 5.4 13 C4.46 13 3.7 12.24 3.7 11.3 C3.7 10.36 4.46 9.6 5.4 9.6 C6.34 9.6 7.1 10.36 7.1 11.3 Z", 0f, emptyList()),
                ArtworkStroke(StrokeKind.Fill, "M20.3 11.3 C20.3 12.24 19.54 13 18.6 13 C17.66 13 16.9 12.24 16.9 11.3 C16.9 10.36 17.66 9.6 18.6 9.6 C19.54 9.6 20.3 10.36 20.3 11.3 Z", 0f, emptyList()),
                ArtworkStroke(StrokeKind.Stroke, "M12 9 L12.9 5.4 L16 6.1", 1.2f, emptyList()),
                ArtworkStroke(StrokeKind.Fill, "M17.9 6.2 C17.9 6.92 17.32 7.5 16.6 7.5 C15.88 7.5 15.3 6.92 15.3 6.2 C15.3 5.48 15.88 4.9 16.6 4.9 C17.32 4.9 17.9 5.48 17.9 6.2 Z", 0f, emptyList()),
                ArtworkStroke(StrokeKind.Knockout, "M10.65 12.9 C10.65 13.59 10.09 14.15 9.4 14.15 C8.71 14.15 8.15 13.59 8.15 12.9 C8.15 12.21 8.71 11.65 9.4 11.65 C10.09 11.65 10.65 12.21 10.65 12.9 Z", 0f, emptyList()),
                ArtworkStroke(StrokeKind.Knockout, "M15.85 12.9 C15.85 13.59 15.29 14.15 14.6 14.15 C13.91 14.15 13.35 13.59 13.35 12.9 C13.35 12.21 13.91 11.65 14.6 11.65 C15.29 11.65 15.85 12.21 15.85 12.9 Z", 0f, emptyList()),
            ),
            cuts = listOf(
                ArtworkStroke(StrokeKind.Stroke, "M9.3 15.6 C10.8 16.8 13.2 16.8 14.7 15.6", 1.1f, emptyList()),
            ),
        ),
        LinkSite.LINKED_IN to SiteMark(
            tile = listOf(0xFF0A66C2),
            ink = 0xFFFFFFFF,
            shapes = listOf(
                ArtworkStroke(StrokeKind.Fill, "M8.75 6.8 C8.75 7.66 8.06 8.35 7.2 8.35 C6.34 8.35 5.65 7.66 5.65 6.8 C5.65 5.94 6.34 5.25 7.2 5.25 C8.06 5.25 8.75 5.94 8.75 6.8 Z", 0f, emptyList()),
                ArtworkStroke(StrokeKind.Fill, "M5.9 9.7 L8.5 9.7 L8.5 18.2 L5.9 18.2 Z", 0f, emptyList()),
                ArtworkStroke(StrokeKind.Fill, "M10.4 9.7 L12.9 9.7 L12.9 10.9 C13.4 10 14.4 9.4 15.6 9.4 C18 9.4 18.8 11 18.8 13.3 L18.8 18.2 L16.2 18.2 L16.2 13.8 C16.2 12.6 15.9 11.7 14.8 11.7 C13.5 11.7 13 12.6 13 13.8 L13 18.2 L10.4 18.2 Z", 0f, emptyList()),
            ),
        ),
        LinkSite.TELEGRAM to SiteMark(
            tile = listOf(0xFF229ED9),
            ink = 0xFFFFFFFF,
            shapes = listOf(
                ArtworkStroke(StrokeKind.Fill, "M4.6 11.6 L18.4 6.2 C19.2 5.9 19.8 6.4 19.6 7.3 L17.3 18 C17.1 18.8 16.4 19 15.7 18.6 L12.2 16 L10.5 17.7 C10.2 18 10 18.1 9.6 18.1 L9.9 14.4 L16.4 8.5 C16.7 8.2 16.3 8 16 8.2 L7.9 13.3 L4.7 12.3 C4 12.1 3.9 11.9 4.6 11.6 Z", 0f, emptyList()),
            ),
        ),
        LinkSite.MAPS to SiteMark(
            tile = listOf(0xFF34A853),
            ink = 0xFFFFFFFF,
            shapes = listOf(
                ArtworkStroke(StrokeKind.Fill, "M12 20 C8.5 16 6.5 13.1 6.5 10.1 C6.5 7 9 4.5 12 4.5 C15 4.5 17.5 7 17.5 10.1 C17.5 13.1 15.5 16 12 20 Z", 0f, emptyList()),
                ArtworkStroke(StrokeKind.Knockout, "M14.1 10 C14.1 11.16 13.16 12.1 12 12.1 C10.84 12.1 9.9 11.16 9.9 10 C9.9 8.84 10.84 7.9 12 7.9 C13.16 7.9 14.1 8.84 14.1 10 Z", 0f, emptyList()),
            ),
        ),
    )
}
