use super::*;

fn quote_of(split: &Split) -> (&QuoteKind, &str) {
    let (kind, text) = split.quote.as_ref().expect("citation détectée");
    (kind, text.as_str())
}

// Texte

#[test]
fn reply_with_attribution_and_quoted_lines() {
    let split = split_text(
        "Parfait, je bloque le créneau.\n\nLe mer. 10 déc. 2026 à 10:02, Thomas <thomas@exemple.fr> a écrit :\n> Jeudi 14h ça me va.\n>\n> Le mer. 10 déc. à 09:14, Julien a écrit :\n>> Salut Thomas,\n",
    );
    assert_eq!(split.useful, "Parfait, je bloque le créneau.");
    let (kind, quote) = quote_of(&split);
    assert_eq!(*kind, QuoteKind::Reply);
    assert!(quote.starts_with("Le mer. 10 déc. 2026 à 10:02"), "{quote}");
    assert!(quote.contains(">> Salut Thomas,"));
}

#[test]
fn attribution_wrapped_over_two_lines() {
    let split = split_text(
        "Merci !\n\nOn Wed, Dec 10, 2026 at 10:02 AM Thomas <\nthomas@exemple.fr> wrote:\n\n> Jeudi 14h ça me va.\n",
    );
    assert_eq!(split.useful, "Merci !");
    assert!(quote_of(&split).1.starts_with("On Wed, Dec 10"));
}

#[test]
fn signature_placed_below_the_quoted_history() {
    let split = split_text(
        "Bonjour Thomas,\n\nJe m'occupe de ça.\n\nAlexis\n\nLe 26/12/08 16:38, Thomas a écrit :\n> Bonjour,\n>\n> J'ai installé deux services.\n>\n> Cordialement,\n>\n>\n\n-- \nAlexis Fournier - Administrateur Système\nSysnove, au service de vos serveurs\n - http://www.sysnove.fr/\n - 05.64.11.50.52\n",
    );
    assert_eq!(split.useful, "Bonjour Thomas,\n\nJe m'occupe de ça.\n\nAlexis");
    let (kind, quote) = quote_of(&split);
    assert_eq!(*kind, QuoteKind::Reply);
    assert!(
        quote.starts_with("Le 26/12/08 16:38") && quote.ends_with("> Cordialement,\n>\n>"),
        "{quote}"
    );
    assert_eq!(
        split.signature.as_deref(),
        Some(
            "Alexis Fournier - Administrateur Système\nSysnove, au service de vos serveurs\n - http://www.sysnove.fr/\n - 05.64.11.50.52"
        )
    );
}

#[test]
fn a_reply_written_below_the_quote_is_not_mistaken_for_a_signature() {
    let split = split_text("> Tu viens jeudi ?\n\nOui, à 14h.\n-- \nThomas\n");
    assert!(
        split.quote.is_none(),
        "réponse sous la citation : rien n'est replié"
    );
}

#[test]
fn interleaved_reply_is_not_folded() {
    let split = split_text(
        "Réponses dans le texte.\n\n> Tu viens jeudi ?\nOui, à 14h.\n> Et la checklist ?\nJe l'envoie ce soir.\n",
    );
    assert!(split.quote.is_none());
    assert!(split.useful.contains("Je l'envoie ce soir."));
}

#[test]
fn forwarded_message_in_text() {
    let split = split_text(
        "Voici le planning, à valider avant vendredi.\n\n---------- Forwarded message ---------\nDe : Direction pédagogique <direction@exemple.fr>\nDate: lun. 8 déc. 2026 à 17:12\nSubject: Sessions T1\nTo: Formation <formation@exemple.fr>\n\nMerci de prévoir deux sessions par établissement.\n",
    );
    assert_eq!(split.useful, "Voici le planning, à valider avant vendredi.");
    let (kind, quote) = quote_of(&split);
    assert_eq!(*kind, QuoteKind::Forward);
    let (headers, body) = forward_headers(quote);
    assert_eq!(
        headers,
        vec![
            (
                "De".to_owned(),
                "Direction pédagogique <direction@exemple.fr>".to_owned()
            ),
            ("Date".to_owned(), "lun. 8 déc. 2026 à 17:12".to_owned()),
            ("Subject".to_owned(), "Sessions T1".to_owned()),
            ("To".to_owned(), "Formation <formation@exemple.fr>".to_owned()),
        ]
    );
    assert_eq!(body, "Merci de prévoir deux sessions par établissement.");
}

#[test]
fn forward_header_values_keep_their_leading_punctuation() {
    let (headers, _) = forward_headers(
        "-------- Forwarded Message --------\nFrom: <alice@example.org>\nSubject: [Urgent] Réunion\n*Date:* *lundi*\n\nCorps.",
    );
    assert_eq!(
        headers,
        vec![
            ("From".to_owned(), "<alice@example.org>".to_owned()),
            ("Subject".to_owned(), "[Urgent] Réunion".to_owned()),
            ("Date".to_owned(), "*lundi*".to_owned()),
        ]
    );
}

#[test]
fn apple_mail_forward_in_text() {
    let split = split_text(
        "\nBegin forwarded message:\n\nFrom: Julien <j@exemple.fr>\nSubject: Planning\n\nVoici.\n",
    );
    assert_eq!(split.useful, "");
    assert_eq!(*quote_of(&split).0, QuoteKind::Forward);
}

#[test]
fn outlook_header_block_in_text() {
    let split = split_text(
        "Merci, le mardi matin serait idéal pour nous.\n\n________________________________\nDe : Thomas <thomas@exemple.fr>\nEnvoyé : mardi 9 décembre 2026 16:40\nÀ : Direction <direction@exemple.fr>\nObjet : RE: Formation des équipes en janvier\n\nBonjour, oui, je transmets à l'équipe formation.\n",
    );
    assert_eq!(split.useful, "Merci, le mardi matin serait idéal pour nous.");
    let (kind, quote) = quote_of(&split);
    assert_eq!(*kind, QuoteKind::Reply);
    assert!(quote.starts_with("De : Thomas"), "{quote}");
}

#[test]
fn outlook_forward_is_recognized_by_its_subject() {
    let split = split_text(
        "Pour info.\n\nFrom: Julien <j@exemple.fr>\nSent: Monday, December 8, 2026 5:12 PM\nTo: Thomas\nSubject: TR: Sessions T1\n\nCorps.\n",
    );
    assert_eq!(*quote_of(&split).0, QuoteKind::Forward);
}

#[test]
fn original_message_separator() {
    let split = split_text(
        "D'accord.\n\n-----Original Message-----\nFrom: Julien\nSent: lundi\nSubject: Re: Point\n\nOn se cale ça ?\n",
    );
    assert_eq!(split.useful, "D'accord.");
    assert_eq!(*quote_of(&split).0, QuoteKind::Reply);
}

#[test]
fn signature_after_the_delimiter_is_set_apart() {
    let split = split_text(
        "Bonjour,\nLe document est en pièce jointe.\n\n-- \nThomas Martin\n06 12 34 56 78\n\nLe 9 déc. 2026, Julien a écrit :\n> Tu peux m'envoyer le document ?\n",
    );
    assert_eq!(split.useful, "Bonjour,\nLe document est en pièce jointe.");
    assert_eq!(split.signature.as_deref(), Some("Thomas Martin\n06 12 34 56 78"));
    assert!(split.quote.is_some());
}

#[test]
fn mobile_signature() {
    let split = split_text("Je regarde ça ce soir.\n\nEnvoyé de mon iPhone");
    assert_eq!(split.useful, "Je regarde ça ce soir.");
    assert_eq!(split.signature.as_deref(), Some("Envoyé de mon iPhone"));
}

#[test]
fn a_long_text_after_dashes_is_not_a_signature() {
    let body = format!("Intro\n--\n{}", "ligne\n".repeat(30));
    assert!(split_text(&body).signature.is_none());
}

#[test]
fn plain_message_stays_whole() {
    let split = split_text("Bonjour,\n\nÀ jeudi.\nThomas");
    assert_eq!(split.useful, "Bonjour,\n\nÀ jeudi.\nThomas");
    assert!(split.quote.is_none() && split.signature.is_none());
}

// Comparaison avec le fil

#[test]
fn counts_the_quoted_messages_already_in_the_thread() {
    let quote = "Le mer. 10 déc., Thomas a écrit :\n> Jeudi 14h ça me va. Je prépare le message\n> aux clients et la checklist de rollback.\n>\n> Le mer. 10 déc., Julien a écrit :\n>> Salut Thomas, on peut caler la bascule jeudi ?";
    let earlier = [
        "Salut Thomas, on peut caler la bascule jeudi ?",
        "Jeudi 14h ça me va. Je prépare le message aux clients et la checklist de rollback.",
        "Un autre message sans rapport, assez long pour compter.",
        "Ok",
    ];
    assert_eq!(quoted_messages(quote, &earlier), 2);
}

#[test]
fn finds_a_quote_without_any_marker() {
    let earlier = ["Bonjour, pouvez-vous me confirmer la date de la formation des équipes ?"];
    let text = "C'est confirmé pour le 14.\n\nThomas\nDirection\nBonjour, pouvez-vous me confirmer\nla date de la formation des équipes ?";
    let split = unmarked_quote(text, &earlier).expect("citation retrouvée");
    assert_eq!(split.useful, "C'est confirmé pour le 14.\n\nThomas\nDirection");
    assert_eq!(*quote_of(&split).0, QuoteKind::Reply);
    assert!(
        unmarked_quote(
            "Bonjour, pouvez-vous me confirmer la date de la formation des équipes ?",
            &earlier
        )
        .is_none(),
        "un message identique n'est pas une citation"
    );
    assert!(unmarked_quote("Rien à voir.", &earlier).is_none());
}

#[test]
fn a_reply_after_an_unmarked_quote_stays_useful() {
    let earlier = ["Bonjour, pouvez-vous me confirmer la date de la formation des équipes ?"];
    let text = "Je reprends votre question :\nBonjour, pouvez-vous me confirmer la date de la formation des équipes ?\nC'est confirmé pour le 14, salle B.";
    assert!(unmarked_quote(text, &earlier).is_none());
}

// HTML

#[test]
fn gmail_reply() {
    let split = split_html(
        r#"<div dir="ltr">Parfait, merci.<div><br></div><div class="gmail_signature" data-smartmail="gmail_signature">Thomas</div></div><br><div class="gmail_quote gmail_quote_container"><div dir="ltr" class="gmail_attr">Le mer. 10 déc. 2026, Julien a écrit :<br></div><blockquote class="gmail_quote">Salut Thomas</blockquote></div>"#,
    );
    assert!(split.useful.contains("Parfait, merci."));
    assert!(
        !split.useful.contains("Salut Thomas") && !split.useful.contains("gmail_signature"),
        "{}",
        split.useful
    );
    let (kind, quote) = quote_of(&split);
    assert_eq!(*kind, QuoteKind::Reply);
    assert!(
        quote.contains("a écrit") && quote.contains("Salut Thomas"),
        "{quote}"
    );
    assert!(split.signature.as_deref().is_some_and(|s| s.contains("Thomas")));
}

#[test]
fn gmail_forward() {
    let split = split_html(
        r#"<div dir="ltr">Pour info.<br><br><div class="gmail_quote"><div dir="ltr" class="gmail_attr">---------- Forwarded message ---------<br>De : <b>Julien</b><br>Subject: Planning<br></div><br>Voici.</div></div>"#,
    );
    assert!(split.useful.contains("Pour info."));
    assert_eq!(*quote_of(&split).0, QuoteKind::Forward);
}

#[test]
fn apple_mail_reply_keeps_the_style_sheet_in_both_parts() {
    let split = split_html(
        r#"<html><head><style>.x{color:red}</style></head><body><div>Ok pour moi.</div><div><br><blockquote type="cite"><div>Le 10 déc. 2026 à 10:02, Julien a écrit :</div><div>On se voit jeudi ?</div></blockquote></div></body></html>"#,
    );
    assert!(split.useful.contains("Ok pour moi.") && !split.useful.contains("jeudi"));
    let quote = quote_of(&split).1;
    assert!(
        quote.contains("On se voit jeudi ?") && quote.contains(".x{color:red}"),
        "{quote}"
    );
}

#[test]
fn apple_mail_forward() {
    let split = split_html(
        r#"<div>Regarde ça.</div><div><br><div>Begin forwarded message:</div><br class="Apple-interchange-newline"><blockquote type="cite"><div><b>From: </b>Julien</div><div>Voici.</div></blockquote></div>"#,
    );
    assert!(split.useful.contains("Regarde ça.") && !split.useful.contains("Begin forwarded"));
    assert_eq!(*quote_of(&split).0, QuoteKind::Forward);
}

#[test]
fn thunderbird_reply_with_its_signature() {
    let split = split_html(
        r#"<p>Vu, merci.</p><div class="moz-signature">-- <br>Thomas</div><div class="moz-cite-prefix">Le 10/12/2026 à 10:02, Julien a écrit&nbsp;:<br></div><blockquote type="cite" cite="mid:x@exemple.fr">On se voit jeudi ?</blockquote>"#,
    );
    assert!(split.useful.contains("Vu, merci.") && !split.useful.contains("moz-signature"));
    assert!(quote_of(&split).1.contains("moz-cite-prefix"));
    assert!(split.signature.is_some());
}

#[test]
fn a_reply_after_the_signature_stays_useful() {
    let marked = split_html(
        r#"<p>Vu.</p><div class="moz-signature">-- <br>Thomas</div><blockquote type="cite">Tu viens ?</blockquote><p>Réponse intercalée.</p>"#,
    );
    assert!(marked.quote.is_none());
    assert!(
        marked
            .signature
            .as_deref()
            .is_some_and(|s| s.contains("Thomas") && !s.contains("Réponse"))
    );
    assert!(
        marked.useful.contains("Réponse intercalée.") && marked.useful.contains("Tu viens ?"),
        "{}",
        marked.useful
    );

    let delimited = split_html(
        r#"<p>Vu.</p><p>-- <br>Thomas</p><blockquote type="cite">Tu viens ?</blockquote><p>Réponse.</p>"#,
    );
    assert!(delimited.signature.is_none());
    assert!(delimited.useful.contains("Réponse."), "{}", delimited.useful);
}

#[test]
fn html_signature_placed_below_the_quoted_history() {
    for signature in [
        r#"<div class="moz-signature">-- <br>Thomas</div>"#,
        "<p>-- <br>Thomas</p>",
    ] {
        let split = split_html(&format!(
            r#"<p>Merci.</p><div class="moz-cite-prefix">Le 10 déc., Julien a écrit :</div><blockquote type="cite">Original ?</blockquote>{signature}"#
        ));
        assert!(
            split.useful.contains("Merci.")
                && !split.useful.contains("Original")
                && !split.useful.contains("Thomas"),
            "{}",
            split.useful
        );
        let (_, quote) = quote_of(&split);
        assert!(
            quote.contains("Original ?") && !quote.contains("Thomas"),
            "{quote}"
        );
        assert!(split.signature.as_deref().is_some_and(|s| s.contains("Thomas")));
    }
    let reply_after = split_html(
        r#"<p>Merci.</p><blockquote type="cite">Original ?</blockquote><div class="moz-signature">-- <br>Thomas</div><p>Réponse.</p>"#,
    );
    assert!(
        reply_after.quote.is_none(),
        "une réponse suit la signature : rien n'est replié"
    );
    let long_reply = split_html(&format!(
        r#"<p>Merci.</p><blockquote type="cite">Original ?</blockquote><p>-- <br>{}</p>"#,
        "Une longue réponse écrite sous la citation. ".repeat(40)
    ));
    assert!(long_reply.quote.is_none() && long_reply.signature.is_none());
}

#[test]
fn a_reply_sharing_its_block_with_the_attribution_stays_useful() {
    let split = split_html(
        r#"<div>Ma réponse<br>Le 10 décembre, Alice a écrit :</div><blockquote type="cite">Original</blockquote>"#,
    );
    assert!(
        split.useful.contains("Ma réponse") && !split.useful.contains("a écrit"),
        "{}",
        split.useful
    );
    let quote = quote_of(&split).1;
    assert!(
        quote.contains("a écrit") && quote.contains("Original") && !quote.contains("Ma réponse"),
        "{quote}"
    );

    let alone = split_html(
        r#"<p>Ok.</p><div>Le 10 décembre, Alice a écrit :</div><blockquote type="cite">Original</blockquote>"#,
    );
    assert!(
        quote_of(&alone).1.starts_with("<div>Le 10 décembre"),
        "{}",
        quote_of(&alone).1
    );
}

#[test]
fn outlook_reply() {
    let split = split_html(
        r#"<div class="WordSection1"><p class="MsoNormal">Merci, mardi matin.</p><p class="MsoNormal">&nbsp;</p><div style="border:none;border-top:solid #E1E1E1 1.0pt"><p class="MsoNormal"><b>De :</b> Thomas &lt;thomas@exemple.fr&gt;<br><b>Envoyé :</b> mardi 9 décembre 2026 16:40<br><b>À :</b> Direction<br><b>Objet :</b> RE: Formation</p></div><p class="MsoNormal">Bonjour, je transmets.</p></div>"#,
    );
    assert!(
        split.useful.contains("Merci, mardi matin.") && !split.useful.contains("je transmets"),
        "{}",
        split.useful
    );
    let quote = quote_of(&split).1;
    assert!(
        quote.contains("Envoyé") && quote.contains("je transmets"),
        "{quote}"
    );
}

#[test]
fn outlook_web_reply() {
    let split = split_html(
        r#"<div>Bien reçu.</div><div id="appendonsend"></div><hr style="display:inline-block;width:98%"><div id="divRplyFwdMsg"><b>From:</b> Julien<br><b>Sent:</b> Monday<br><b>Subject:</b> Planning</div><div>Le planning.</div>"#,
    );
    assert!(
        split.useful.contains("Bien reçu.")
            && !split.useful.contains("Le planning")
            && !split.useful.contains("<hr"),
        "{}",
        split.useful
    );
    assert!(quote_of(&split).1.contains("Le planning."));
}

#[test]
fn interleaved_html_reply_is_not_folded() {
    let split = split_html(
        r#"<div>Réponses dans le texte :</div><blockquote type="cite">Tu viens jeudi ?</blockquote><div>Oui, à 14h.</div><blockquote type="cite">Et la checklist ?</blockquote><div>Ce soir.</div>"#,
    );
    assert!(split.quote.is_none());
}

#[test]
fn an_image_answering_below_the_quote_is_not_folded() {
    let split = split_html(
        r#"<p>Voilà :</p><blockquote type="cite">Tu peux m'envoyer une capture ?</blockquote><p><img src="cid:capture"></p>"#,
    );
    assert!(split.quote.is_none(), "l'image est la réponse");
    let pixel = split_html(
        r#"<p>Ok.</p><blockquote type="cite">Question ?</blockquote><img src="https://pixel.fr/t.gif" width="1" height="1">"#,
    );
    assert!(pixel.quote.is_some(), "un pixel de suivi n'est pas une réponse");
}

#[test]
fn html_without_quote_is_returned_unchanged() {
    let html = r#"<table><tr><td>Newsletter</td></tr></table>"#;
    let split = split_html(html);
    assert_eq!(split.useful, html);
    assert!(split.quote.is_none() && split.signature.is_none());
}

#[test]
fn message_prefers_its_plain_text_part_and_falls_back_to_html() {
    let split = split_message(Some("Ok.\n\n> Question ?"), Some("<p>ignoré</p>"));
    assert_eq!(split.useful, "Ok.");
    let split = split_message(
        None,
        Some(
            r#"<div>Ok.</div><blockquote type="cite"><div>Le 10 déc., Julien a écrit :</div>Question ?</blockquote>"#,
        ),
    );
    assert_eq!(split.useful.trim(), "Ok.");
    assert!(quote_of(&split).1.contains("Question ?"));
}

#[test]
fn html_is_cut_where_a_quote_found_in_its_text_begins() {
    let html = "<p>C'est confirmé pour le 14.</p><p>Thomas</p><div><p>Bonjour, pouvez-vous me&nbsp;confirmer</p><p>la date de la <b>formation</b> des équipes ?</p></div>";
    let split = split_html_at(
        html,
        "Bonjour, pouvez-vous me confirmer\nla date de la formation des équipes ?",
    )
    .expect("découpé");
    assert!(
        split.useful.contains("confirmé pour le 14") && split.useful.contains("Thomas"),
        "{}",
        split.useful
    );
    assert!(!split.useful.contains("pouvez-vous"), "{}", split.useful);
    let (kind, quote) = quote_of(&split);
    assert_eq!(*kind, QuoteKind::Reply);
    assert!(
        quote.contains("pouvez-vous") && quote.contains("<b>formation</b>"),
        "{quote}"
    );
    assert!(split_html_at(html, "Un texte absent du message, assez long pour compter.").is_none());
}

#[test]
fn an_image_after_an_unmarked_quote_stays_useful() {
    let html = r#"<p>Intro.</p><p>Bonjour, pouvez-vous me confirmer la date de la formation ?</p><p><img src="cid:capture"></p>"#;
    assert!(
        split_html_at(
            html,
            "Bonjour, pouvez-vous me confirmer la date de la formation ?"
        )
        .is_none()
    );
}

#[test]
fn html_signature_spread_over_several_blocks_below_the_quote() {
    let split = split_html(
        r#"<p>Merci.</p><blockquote type="cite">Original ?</blockquote><div>-- </div><div>Alex</div><div>Sysnove</div>"#,
    );
    assert!(
        split.useful.contains("Merci.") && !split.useful.contains("Alex"),
        "{}",
        split.useful
    );
    assert!(quote_of(&split).1.contains("Original ?"));
    assert!(
        split
            .signature
            .as_deref()
            .is_some_and(|s| s.contains("Alex") && s.contains("Sysnove"))
    );
    let quoted_after = split_html(
        r#"<p>Merci.</p><blockquote type="cite">Original ?</blockquote><div>-- </div><div>Alex</div><blockquote type="cite">Autre ?</blockquote><p>Réponse.</p>"#,
    );
    assert!(quoted_after.quote.is_none());
}
